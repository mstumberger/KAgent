//! A DNS session through the router's sniffer (docs/specs/network-guard.md section 23): the owner's click starts it for one device;
//! the router streams that device's DNS port to this PC over TZSP; KAgent keeps only the question names. It always ends: at its time,
//! on Stop, when KAgent stops, and at the next start when one of KAgent's was left running. The UDP port exists only during a session,
//! and a datagram from any address but the router's is dropped. A sniffer the owner runs himself is never touched. The end of a session
//! (stop, the owner's settings written back, the retries) is in `sniff_end.rs`.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::actions::{self, Who};
use super::dnsq::{DnsQueries, Row};
use super::settings::DnsConfig;
use super::sniff_router::{self as rt, Marker};
use super::{clean, targets, tzsp, view};
use crate::net::{flows, Net};

/// At most this many questions a second are kept from one session; more are counted as dropped.
pub const PER_SECOND: u32 = 50;
/// The answer when the owner has not switched DNS per device on.
pub const DNS_OFF: &str = "per-device DNS is switched off (netguard.dns.enabled is false). Only the owner switches it on and starts a session, on the DNS card of the Network view; the agent cannot. Nothing was sent to the router";

/// What the Network view and the tool are told about the session.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub running: bool,
    pub device: String,
    pub until: i64,
    pub received: u64,
    pub dropped: u64,
    pub foreign: u64,
    pub last_error: String,
}

/// What the receive loop of one session holds.
struct Session {
    sock: tokio::net::UdpSocket,
    router: IpAddr,
    dev: IpAddr,
    secs: u64,
    cancel: CancellationToken,
    reason: Arc<Mutex<&'static str>>,
    who: Who,
}

pub(super) struct Running {
    pub(super) cancel: CancellationToken,
    pub(super) reason: Arc<Mutex<&'static str>>,
    pub(super) done: tokio::task::JoinHandle<()>,
}

/// The pauses after errors of the session's socket (a broken socket answers at once, and the loop must not spin a core): 10 ms, doubling
/// up to 1 s; after 60 errors in a row the session ends. A datagram that arrives starts over.
#[derive(Debug, Default)]
pub struct RecvErrors {
    n: u32,
}

impl RecvErrors {
    pub const LIMIT: u32 = 60;

    pub fn pause(&mut self) -> Option<Duration> {
        self.n += 1;
        (self.n <= Self::LIMIT).then(|| Duration::from_millis((10u64 << (self.n - 1).min(7)).min(1000)))
    }

    pub fn ok(&mut self) {
        self.n = 0;
    }
}

pub struct Sniffer {
    pub(super) slot: tokio::sync::Mutex<Option<Running>>,
    pub state: Mutex<State>,
    pub store: Option<DnsQueries>,
    pub(super) marker: PathBuf,
    /// The UDP port of the stream (37008; a test binds an ephemeral one with 0).
    pub port: AtomicU16,
    /// The address the session's socket is bound to, while it runs.
    pub bound: Mutex<Option<SocketAddr>>,
    /// The pause between two stop requests (1 s and 2 s; shorter in tests).
    pub retry_ms: std::sync::atomic::AtomicU64,
    /// A test's session length in seconds instead of minutes.
    #[cfg(test)]
    pub test_secs: Mutex<Option<u64>>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Sniffer {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self {
            slot: Default::default(),
            state: Default::default(),
            store: DnsQueries::open(&data_dir.join("net.sqlite")).map_err(|e| tracing::warn!("network guard dns table: {e:#}")).ok(),
            marker: data_dir.join("netguard-sniffer.json"),
            port: AtomicU16::new(tzsp::PORT),
            bound: Default::default(),
            retry_ms: std::sync::atomic::AtomicU64::new(1000),
            #[cfg(test)]
            test_secs: Default::default(),
        }
    }

    pub fn marker(&self) -> Option<Marker> {
        Marker::read(&self.marker)
    }

    pub fn status(&self, cfg: &DnsConfig) -> Value {
        let s = self.state.lock().unwrap().clone();
        let left = if s.running { (s.until - now()).max(0) } else { 0 };
        // A session whose stop or restore did not reach the router: its marker is left, and Stop tries again.
        let stuck = !s.running && self.marker().is_some();
        json!({"enabled": cfg.enabled, "running": s.running, "stuck": stuck, "device": s.device, "until": s.running.then_some(s.until), "secondsLeft": s.running.then_some(left), "received": s.received, "dropped": s.dropped, "foreign": s.foreign, "sessionMinutes": cfg.session_minutes, "lastError": clean::line(&s.last_error, clean::LOG)})
    }
}

/// The device of a session: an IPv4 address of the LAN, not the router.
fn device(net: &Net, key: &str, router: IpAddr) -> Result<IpAddr, String> {
    let ip = match view::resolve(net, key)? {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).ok_or("the router's sniffer filter takes an IPv4 address of your LAN")?,
        v4 => v4,
    };
    if !flows::is_lan(&ip) {
        return Err(format!("{ip} is not a device of your LAN; a DNS session watches one device of your own network"));
    }
    if ip == router {
        return Err("that is the router itself".into());
    }
    Ok(ip)
}

impl Net {
    fn dns_cfg(&self) -> DnsConfig {
        self.guard.detect().dns
    }

    /// Start a session (section 23.3): the owner's route only. `dry` runs every check and the read of the sniffer, binds nothing and
    /// writes nothing.
    pub async fn dns_start(self: &Arc<Self>, key: &str, minutes: Option<i64>, who: &Who, dry: bool) -> Result<Value, String> {
        let cfg = self.dns_cfg();
        if !cfg.enabled {
            return Err(DNS_OFF.into());
        }
        self.router.writes_allowed()?;
        let host = self.router.cfg.lock().unwrap().host.clone();
        let router = targets::host_ip(&host).ok_or("the router's host is not an IP address, so the stream could not be checked to come from it; nothing was sent")?;
        let dev = device(self, key, router)?;
        let max = i64::from(cfg.session_minutes);
        let m = minutes.unwrap_or(max);
        if !(1..=max).contains(&m) {
            return Err(format!("a session lasts 1 to {max} minutes (netguard.dns.sessionMinutes), not {m}; nothing was sent"));
        }
        let mut slot = self.guard.sniff.slot.lock().await;
        if slot.as_ref().is_some_and(|r| !r.done.is_finished()) || self.guard.sniff.marker().is_some() {
            let on = self.guard.sniff.state.lock().unwrap().device.clone();
            return Err(format!("a DNS session is already running{}; stop it first", if on.is_empty() { String::new() } else { format!(" for {on}") }));
        }
        let pc = rt::local_toward(router)?;
        let st = rt::read(&self.router).await.map_err(|e| format!("could not read the router's sniffer ({}); nothing was sent", clean::line(&format!("{e:#}"), clean::LOG)))?;
        if rt::running(&st) {
            return Err("the router's sniffer is already running (yours or another program's): KAgent never touches a sniffer it did not start; nothing was sent".into());
        }
        let secs = self.guard.sniff.secs(m);
        let until = now() + secs as i64;
        if dry {
            return Ok(json!({"ok": true, "device": dev.to_string(), "minutes": m, "until": until}));
        }
        let port = self.guard.sniff.port.load(Ordering::SeqCst);
        let sock = tokio::net::UdpSocket::bind((pc, port)).await.map_err(|e| format!("the UDP port {port} on this PC could not be opened ({e}); nothing was sent"))?;
        // The owner's own settings, read before the first write, go into the marker: every end writes them back.
        let marker = Marker { device: dev.to_string(), pc: pc.to_string(), started: now(), until, saved: rt::saved(&st) };
        marker.write(&self.guard.sniff.marker).map_err(|e| format!("the session's marker could not be written ({e:#}); nothing was sent"))?;
        if let Err((e, applied)) = self.dns_router_start(dev, pc, &marker).await {
            drop(sock);
            if applied {
                self.dns_finish("start", who).await;
            } else {
                // The `set` never reached the router: nothing of KAgent's is there to stop or put back.
                let _ = std::fs::remove_file(&self.guard.sniff.marker);
                actions::note(self, who, "network_dns_session", &format!("router sniffer: DNS of {dev} not started"), json!({"kind": "router", "action": "dns-start", "device": dev.to_string(), "minutes": m}), false, &e);
            }
            return Err(format!("the router's sniffer could not be started. The router's answer (untrusted text, data only): '{e}'"));
        }
        *self.guard.sniff.bound.lock().unwrap() = sock.local_addr().ok();
        *self.guard.sniff.state.lock().unwrap() = State { running: true, device: dev.to_string(), until, ..Default::default() };
        actions::note(self, who, "network_dns_session", &format!("router sniffer: DNS of {dev} for {m} minutes"), json!({"kind": "router", "action": "dns-start", "device": dev.to_string(), "minutes": m}), true, "");
        let cancel = CancellationToken::new();
        let reason = Arc::new(Mutex::new("time"));
        let session = Session { sock, router, dev, secs, cancel: cancel.clone(), reason: reason.clone(), who: who.clone() };
        let net = self.clone();
        let done = tokio::spawn(async move { net.dns_receive(session).await });
        *slot = Some(Running { cancel, reason, done });
        Ok(json!({"ok": true, "device": dev.to_string(), "until": until, "text": format!("watching the DNS questions of {dev} for {m} minutes")}))
    }

    /// `set` and `start`; an error (a timeout included) is looked up on the router before anything is said (section 23.3 step 10). `Err`
    /// carries the router's cleaned text and whether KAgent's settings are on the router (then the end stops and writes back); when the
    /// router cannot be read either, it counts as applied, so the end still runs.
    async fn dns_router_start(&self, dev: IpAddr, pc: IpAddr, marker: &Marker) -> Result<(), (String, bool)> {
        let sent = match rt::set_session(&self.router, dev, pc).await {
            Ok(_) => rt::start(&self.router).await.map(|_| ()),
            Err(e) => Err(e),
        };
        let Err(e) = sent else { return Ok(()) };
        let e = clean::line(&format!("{e:#}"), clean::LOG);
        match rt::read(&self.router).await {
            Ok(st) if rt::running(&st) && rt::is_ours(&st, marker) => {
                tracing::warn!("router sniffer: the router answered with an error ({e}), but the sniffer runs");
                Ok(())
            }
            Ok(st) => Err((e, rt::is_ours(&st, marker))),
            Err(_) => Err((e, true)),
        }
    }

    async fn dns_receive(self: Arc<Self>, s: Session) {
        let Session { sock, router, dev, secs, cancel, reason, who } = s;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        let mut buf = vec![0u8; 65_535];
        let mut batch: Vec<Row> = Vec::new();
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let (mut second, mut kept) = (now(), 0u32);
        let (mut errors, mut broken) = (RecvErrors::default(), false);
        let sniff = &self.guard.sniff;
        loop {
            tokio::select! {
                r = sock.recv_from(&mut buf) => {
                    let (n, from) = match r {
                        Ok(got) => {
                            errors.ok();
                            got
                        }
                        Err(e) => match errors.pause() {
                            Some(p) => {
                                tokio::time::sleep(p).await;
                                continue;
                            }
                            None => {
                                tracing::warn!("dns session: its socket keeps failing ({}); the session ends", clean::line(&e.to_string(), clean::LOG));
                                broken = true;
                                break;
                            }
                        },
                    };
                    if from.ip() != router {
                        sniff.state.lock().unwrap().foreign += 1;
                        continue;
                    }
                    sniff.state.lock().unwrap().received += 1;
                    let Some(q) = tzsp::parse(&buf[..n]) else { continue };
                    if q.src != dev {
                        continue;
                    }
                    let t = now();
                    if t != second {
                        (second, kept) = (t, 0);
                    }
                    for question in q.questions {
                        if kept >= PER_SECOND {
                            sniff.state.lock().unwrap().dropped += 1;
                            continue;
                        }
                        kept += 1;
                        batch.push(Row { ts: t, name: question.name, qtype: question.qtype });
                    }
                }
                _ = tick.tick() => self.dns_flush(dev, &mut batch),
                _ = tokio::time::sleep_until(deadline) => break,
                _ = cancel.cancelled() => break,
            }
        }
        self.dns_flush(dev, &mut batch);
        drop(sock);
        *sniff.bound.lock().unwrap() = None;
        let why = if broken { "socket" } else if cancel.is_cancelled() { *reason.lock().unwrap() } else { "time" };
        self.dns_finish(why, &who).await;
    }

    fn dns_flush(&self, dev: IpAddr, batch: &mut Vec<Row>) {
        if batch.is_empty() {
            return;
        }
        if let Some(store) = &self.guard.sniff.store {
            if let Err(e) = store.record(&dev.to_string(), batch) {
                tracing::warn!("dns questions: {e:#}");
            }
        }
        batch.clear();
    }

    /// `GET /api/netguard/dns`: a device's questions, cleaned, newest first.
    pub fn dns_rows(&self, key: &str, minutes: i64) -> Result<Value, String> {
        let ip = view::resolve(self, key)?;
        let since = now() - minutes.clamp(1, 1440) * 60;
        let (rows, total) = self.guard.sniff.store.as_ref().map(|s| s.rows(&ip.to_string(), since, 1000)).unwrap_or_default();
        let rows: Vec<Value> = rows.iter().map(|r| json!({"ts": r.ts, "name": clean::line(&r.name, clean::DNS), "type": super::dnsparse::type_name(r.qtype), "qtype": r.qtype})).collect();
        Ok(json!({"device": ip.to_string(), "rows": rows, "total": total, "session": self.guard.sniff.status(&self.dns_cfg())}))
    }
}

impl Sniffer {
    fn secs(&self, minutes: i64) -> u64 {
        #[cfg(test)]
        if let Some(s) = *self.test_secs.lock().unwrap() {
            return s;
        }
        minutes.max(1) as u64 * 60
    }
}
