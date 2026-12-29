//! Pairing a phone (remote.md section 7): the code the owner makes at the machine, the exchange the Gateway passes on, and the lock. The
//! code is in memory only and in one answer, the one the window draws as a QR code. A phone proves that it knows the code; the code itself
//! never comes back.

use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use chrono::{DateTime, TimeDelta, Utc};
use kagent_core::protocol::AgentEvent;
use kagent_core::remote::pair::{PairRequest, Paired, CODE_SECS, NAME_CHARS};
use kagent_core::remote::wire::ToGateway;
use kagent_core::remote::{one_line, Listen, Refusal};
use rand::RngCore;
use serde_json::{json, Value};
use tokio::sync::oneshot;
use tokio::time::{timeout, Instant};

use super::devices::{Device, NotPaired, MAX_DEVICES};
use super::proof::{self, Wrong};
use super::Remote;
use crate::notify::{Channel, Notification, Urgency};
use crate::server::HttpError;

/// The wrong codes that shut pairing until the owner makes a new code.
const MOST_WRONG: u32 = 5;
/// The Gateway has this long to open the pairing listener.
const OPENING: Duration = Duration::from_secs(3);
/// The most bytes of the QR code's text.
const MOST_PAYLOAD: usize = 512;
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Why a code ended, for the audit log.
const ENDED: &str = "ended";
const EXPIRED: &str = "expired";
const LOCKED: &str = "locked";
const LOST: &str = "lost";
const PAIRED: &str = "paired";
const REPLACED: &str = "replaced";

#[derive(Default)]
pub struct Pairing {
    /// One code is made at a time.
    making: tokio::sync::Mutex<()>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    code: Option<Code>,
    /// 5 wrong codes: shut until a new code is made. No time opens it.
    stopped: bool,
    /// A code is being made: who waits for the Gateway's word that the listener is open.
    opening: Option<oneshot::Sender<Result<(), String>>>,
    /// How often the owner ended a code or the window went out of sight: a code that was being made then is not given.
    ends: u64,
}

struct Code {
    text: String,
    until: Instant,
    expires_at: DateTime<Utc>,
    wrong: u32,
    /// What the statement is checked with: the daemon's own values, never those of the request.
    machine: String,
    fingerprint: String,
}

/// A code that was made, for the owner's window and nobody else.
pub struct Made {
    /// The text of the QR code.
    pub payload: String,
    pub expires_at: DateTime<Utc>,
}

/// 20 random bytes in base32.
fn new_code() -> String {
    let mut bytes = [0u8; 20];
    rand::rng().fill_bytes(&mut bytes);
    let bit = |i: usize| usize::from(bytes[i / 8] >> (7 - i % 8) & 1);
    (0..32).map(|c| char::from(ALPHABET[(0..5).fold(0, |n, b| n << 1 | bit(c * 5 + b))])).collect()
}

/// The name of this machine, for display.
fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| one_line(h.trim())).unwrap_or_default()
}

/// What the QR code says (section 7.1), but the machine's name.
pub(super) fn fields(listen: &Listen, address: IpAddr, fingerprint: &str, code: &str, machine: &str, ends: i64) -> Value {
    json!({"k": "kagent-pair", "v": 1, "h": listen.advertise, "p": listen.port, "ph": address, "pp": listen.pairing_port, "f": fingerprint, "c": code, "m": machine, "t": ends})
}

/// The text of the QR code. The machine's name is only shown: it is cut until the text fits.
pub(super) fn payload(mut fields: Value, name: &str) -> String {
    let mut name: Vec<char> = name.chars().take(NAME_CHARS).collect();
    loop {
        fields["n"] = json!(name.iter().collect::<String>());
        let text = fields.to_string();
        if text.len() <= MOST_PAYLOAD || name.pop().is_none() {
            return text;
        }
    }
}

impl Remote {
    /// Make a pairing code; the one before ends. The error is the sentence of section 7.2.
    pub async fn make_code(self: &Arc<Self>) -> Result<Made, String> {
        let _one = self.pairing.making.lock().await;
        let ends = self.pairing.state.lock().unwrap().ends;
        let listen = self.listens().map_err(|why| match why {
            Refusal::Off => "turn remote access on first".to_string(),
            why => format!("the Gateway is not running: {why}"),
        })?;
        let Some(gateway) = self.gateway() else {
            let last = self.view().await["gateway"]["sentence"].as_str().unwrap_or("it is starting").to_string();
            return Err(format!("the Gateway is not running: {last}"));
        };
        let address = listen.pairing.ok_or("set a pairing address: a phone is paired in your home network only")?;
        if self.devices.count() >= MAX_DEVICES {
            return Err(format!("{MAX_DEVICES} phones are paired: revoke one first"));
        }
        let machine = self.devices.machine()?;

        self.end_code(REPLACED);
        let (until, expires_at) = (Instant::now() + Duration::from_secs(CODE_SECS as u64), Utc::now() + TimeDelta::seconds(CODE_SECS));
        self.open_listener(expires_at).await.map_err(|why| {
            self.tell_gateway(ToGateway::Pairing { open: false, until: None });
            format!("the pairing listener cannot open: {why}")
        })?;
        let text = new_code();
        let fields = fields(&listen, address, &gateway.hello.fingerprint, &text, &machine, expires_at.timestamp());
        let made = Made { payload: payload(fields, &host_name()), expires_at };
        {
            let mut state = self.pairing.state.lock().unwrap();
            if state.ends != ends {
                drop(state);
                self.tell_gateway(ToGateway::Pairing { open: false, until: None });
                return Err("the code was ended before it was shown".into());
            }
            state.stopped = false;
            state.code = Some(Code { text, until, expires_at, wrong: 0, machine, fingerprint: gateway.hello.fingerprint });
        }
        self.note(json!({"event": "pairingCode", "expiresAt": expires_at}));
        // A Gateway that went away in between took the listener with it, and the code goes too.
        if self.gateway().is_none() {
            self.end_code(LOST);
            return Err("the pairing listener cannot open: the Gateway went away".into());
        }
        let _ = self.events.send(AgentEvent::RemoteChanged);
        Ok(made)
    }

    async fn open_listener(&self, until: DateTime<Utc>) -> Result<(), String> {
        let (tx, opened) = oneshot::channel();
        self.pairing.state.lock().unwrap().opening = Some(tx);
        if self.tell_gateway(ToGateway::Pairing { open: true, until: Some(until) }).is_none() {
            return Err("the Gateway went away".into());
        }
        let answer = timeout(OPENING, opened).await;
        self.pairing.state.lock().unwrap().opening = None;
        match answer {
            Ok(Ok(opened)) => opened,
            Ok(Err(_)) => Err("the Gateway went away".into()),
            Err(_) => Err("the Gateway did not answer".into()),
        }
    }

    /// The Gateway says what its pairing listener does.
    pub(super) fn listener_is(&self, open: bool, error: Option<String>) {
        let waiting = {
            let mut state = self.pairing.state.lock().unwrap();
            // A close without an error while a code is being made is the end of the code before.
            if !open && error.is_none() && state.opening.is_some() {
                return;
            }
            state.opening.take()
        };
        match (waiting, open) {
            (Some(waiting), true) => drop(waiting.send(Ok(()))),
            (Some(waiting), false) => drop(waiting.send(Err(one_line(&error.unwrap_or_default())))),
            (None, true) => {}
            // Closed at the end of its time, or by a fault: the code is of no use any more.
            (None, false) => self.end_code(LOST),
        }
    }

    /// End the code in force, if there is one.
    fn end_code(&self, cause: &'static str) {
        let Some(code) = self.pairing.state.lock().unwrap().code.take() else { return };
        self.code_is_over(&code, cause);
    }

    fn code_is_over(&self, code: &Code, cause: &'static str) {
        self.tell_gateway(ToGateway::Pairing { open: false, until: None });
        // The Gateway counts the same 120 s, and its word may come a moment early.
        let over = code.until.saturating_duration_since(Instant::now()) < Duration::from_secs(1);
        let cause = if over && [LOST, REPLACED, ENDED].contains(&cause) { EXPIRED } else { cause };
        self.note(json!({"event": "pairingClosed", "cause": cause}));
        let _ = self.events.send(AgentEvent::RemoteChanged);
    }

    /// The owner ends the code early, or does not look at it any more (the window went out of sight).
    pub fn delete_code(&self) {
        self.pairing.state.lock().unwrap().ends += 1;
        self.end_code(ENDED);
    }

    /// A code stands only while the owner looks at the window (section 7.6).
    pub fn follow_window(self: &Arc<Self>, windows: &crate::appwin::AppWindows) {
        let remote = self.clone();
        windows.when_out_of_sight(move || remote.delete_code());
    }

    /// The Gateway is gone, and its listeners with it.
    pub(super) fn pairing_lost(&self) {
        self.pairing.state.lock().unwrap().opening = None;
        self.end_code(LOST);
    }

    pub fn code_in_force(&self) -> bool {
        self.pairing.state.lock().unwrap().code.as_ref().is_some_and(|c| Instant::now() < c.until)
    }

    /// `pairing` and `pairingStopped` of the view.
    pub(super) fn pairing_view(&self) -> (Value, bool) {
        let state = self.pairing.state.lock().unwrap();
        let code = state.code.as_ref().filter(|c| Instant::now() < c.until).map(|c| json!({"expiresAt": c.expires_at, "wrong": c.wrong}));
        (code.unwrap_or(Value::Null), state.stopped)
    }

    /// The exchange (section 7.3 step 6), in the order of the spec. `source`: the phone's address as the Gateway saw it.
    pub fn pair(self: &Arc<Self>, body: &[u8], source: Option<IpAddr>) -> Result<Paired, HttpError> {
        let mut state = self.pairing.state.lock().unwrap();
        let Some(code) = state.code.as_mut().filter(|c| Instant::now() < c.until) else {
            drop(state);
            self.note_quietly("pairingRefused", "no_code", std::time::Instant::now());
            return Err(no("no_code", "no pairing code is in force"));
        };
        let checked = match serde_json::from_slice::<PairRequest>(body) {
            Ok(request) => proof::check(&request, &code.text, &code.machine, &code.fingerprint).map(|()| request),
            Err(_) => Err(Wrong::Shape("this is no pairing request")),
        };
        let request = match checked {
            Ok(request) => request,
            Err(Wrong::Shape(why)) => {
                drop(state);
                self.note_quietly("pairingRefused", "invalid_input", std::time::Instant::now());
                return Err(crate::server::bad_request(why));
            }
            Err(wrong) => {
                code.wrong += 1;
                let count = code.wrong;
                let over = if count >= MOST_WRONG { state.code.take() } else { None };
                state.stopped = over.is_some();
                drop(state);
                let refusal = match (&over, wrong) {
                    (Some(_), _) => no("locked", "pairing was stopped after 5 wrong codes: make a new code at the machine"),
                    (None, Wrong::Signature) => no("wrong_key", "a signature does not belong to its key"),
                    (None, _) => no("wrong_code", "this is not the pairing code"),
                };
                self.note(json!({"event": "pairingRefused", "code": refusal.1, "wrong": count, "source": source}));
                match over {
                    Some(code) => self.code_is_over(&code, LOCKED),
                    None => drop(self.events.send(AgentEvent::RemoteChanged)),
                }
                return Err(refusal);
            }
        };
        let wrong = code.wrong;
        let device = match self.devices.pair(&request, Utc::now()) {
            Ok(device) => device,
            Err(why) => {
                drop(state);
                return Err(match why {
                    NotPaired::Conflict(why) => {
                        self.note(json!({"event": "pairingRefused", "code": "conflict", "wrong": wrong, "source": source}));
                        HttpError(StatusCode::CONFLICT, "conflict", why)
                    }
                    NotPaired::NotWritten(why) => {
                        tracing::warn!("a phone was not paired: {why}");
                        HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", "the list of phones could not be written".into())
                    }
                });
            }
        };
        // Used up before anything else can ask with it: the state was locked all the while.
        let used = state.code.take();
        drop(state);
        let paired = Paired { device_id: device.id.clone(), name: device.name.clone(), machine: used.as_ref().map(|c| c.machine.clone()).unwrap_or_default() };
        self.note(json!({"event": "paired", "device": {"id": device.id, "name": device.name}, "source": source}));
        // The list first: the Gateway waits for the device before it answers the phone.
        self.send_devices();
        if let Some(code) = used {
            self.code_is_over(&code, PAIRED);
        }
        self.announce(&device);
        self.forget_unseen_later();
        Ok(paired)
    }

    /// Forget each phone that never comes, at its time.
    pub(super) fn forget_unseen_later(self: &Arc<Self>) {
        if self.devices.next_unseen().is_none() {
            return;
        }
        let remote = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(remote) = remote.upgrade() {
                let left = match remote.devices.next_unseen() {
                    Some(at) => (at - Utc::now()).to_std().unwrap_or_default(),
                    None => return,
                };
                if left.is_zero() && !remote.forget_unseen() {
                    return;
                }
                drop(remote);
                // The clock may be set meanwhile: it is read again at least every minute.
                tokio::time::sleep(left.min(Duration::from_secs(60))).await;
            }
        });
    }

    /// `false`: the list could not be written.
    fn forget_unseen(&self) -> bool {
        let gone = match self.devices.forget_unseen(Utc::now()) {
            Ok(gone) => gone,
            Err(why) => {
                tracing::warn!("a phone that never came is still listed: {why}");
                return false;
            }
        };
        if !gone.is_empty() {
            self.send_devices();
            for d in gone {
                self.stays.end(&d.id);
                self.left.send_replace(());
                self.note(json!({"event": "revoked", "device": {"id": d.id, "name": d.name}, "cause": "unseen", "stoppedTurns": 0, "stoppedRuns": 0}));
            }
            let _ = self.events.send(AgentEvent::RemoteChanged);
        }
        true
    }

    /// The owner hears of every pairing, in the window and on the desktop.
    fn announce(&self, device: &Device) {
        let text = |name: &str| format!("A phone was paired: {name}. Not you? Revoke it in Settings -> Remote access -> Paired devices.");
        let _ = self.events.send(AgentEvent::keyed_notice("warn", text(&device.name), format!("remote:paired:{}", device.id)));
        let Some(notifier) = self.notifier.clone() else { return };
        // The body of a desktop notification is markup.
        let name = device.name.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let note = Notification { title: "KAgent: a phone was paired".into(), body: text(&name), urgency: Urgency::Critical, channels: vec![Channel::Desktop] };
        tokio::spawn(async move {
            if let Err(e) = notifier.send(note).await {
                tracing::warn!("the notification of a pairing was not shown: {e:#}");
            }
        });
    }
}

fn no(code: &'static str, message: &str) -> HttpError {
    HttpError(StatusCode::FORBIDDEN, code, message.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_160_bits_in_32_characters() {
        let (a, b) = (new_code(), new_code());
        assert!(a.len() == 32 && a != b && a.bytes().all(|c| ALPHABET.contains(&c)));
        // Every character of the alphabet comes up: no bit is lost.
        let many: std::collections::HashSet<char> = (0..200).flat_map(|_| new_code().chars().collect::<Vec<_>>()).collect();
        assert_eq!(many.len(), 32);
    }

    #[test]
    fn the_payload_fits_with_the_longest_names() {
        let fields = |h: &str| json!({"k": "kagent-pair", "v": 1, "h": h, "p": 65535, "ph": "fd00:1111:2222:3333:4444:5555:6666:7777", "pp": 65534, "f": "F".repeat(43), "c": "C".repeat(32), "m": "m_0123456789abcdef", "t": 1798761600});
        let long = payload(fields(&"h".repeat(253)), &"ž".repeat(64));
        assert!(long.len() <= 512, "{}", long.len());
        let v: Value = serde_json::from_str(&long).unwrap();
        assert_eq!((v["h"].as_str().unwrap().len(), v["c"].as_str().unwrap().len()), (253, 32), "only the name is cut");
        let v: Value = serde_json::from_str(&payload(fields("192.0.2.10"), &"n".repeat(64))).unwrap();
        assert_eq!(v["n"].as_str().unwrap().len(), 40);
    }
}
