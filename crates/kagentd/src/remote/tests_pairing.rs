//! Pairing from the daemon's side (remote.md section 7): the code, the exchange, every refusal and the lock. A task plays the Gateway, and
//! software keys play the phone's.

use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use kagent_core::remote::pair::PairRequest;
use ring::hmac;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::tests::{device, rig, Rig, PHONE};
use super::tests_control::{dial, hello, read, say, served, standing, Served};
use super::tests_door::{auth, send, Answer, OWNER};
use super::*;

/// A Gateway that answers every `pairing` message, and what it was told.
struct Gate {
    told: Arc<Mutex<Vec<Value>>>,
    say: mpsc::UnboundedSender<Value>,
    task: JoinHandle<()>,
    _daemon: Served,
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// `trouble`: why the pairing listener cannot open.
async fn gate(r: &Rig, key: &str, trouble: Option<&'static str>) -> Gate {
    let daemon = served(r).await;
    let mut ws = standing(&daemon, key).await;
    let told = Arc::new(Mutex::new(Vec::new()));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let heard = told.clone();
    let task = tokio::spawn(async move {
        loop {
            tokio::select! {
                got = read(&mut ws) => {
                    let Some(message) = got else { return };
                    heard.lock().unwrap().push(message.clone());
                    if message["type"] == "pairing" {
                        let open = message["open"] == true && trouble.is_none();
                        let error = trouble.filter(|_| message["open"] == true);
                        say(&mut ws, json!({"type": "pairingState", "open": open, "error": error})).await;
                    }
                }
                Some(message) = rx.recv() => say(&mut ws, message).await,
            }
        }
    });
    Gate { told, say: tx, task, _daemon: daemon }
}

pub struct Phone {
    device: EcdsaKeyPair,
    step_up: EcdsaKeyPair,
}

fn new_key() -> EcdsaKeyPair {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng).unwrap()
}

/// The SubjectPublicKeyInfo as Android's `PublicKey.getEncoded` gives it.
fn info(point: &[u8]) -> String {
    let head = [0x30, 0x59, 0x30, 0x13, 6, 7, 0x2a, 0x86, 0x48, 0xce, 0x3d, 2, 1, 6, 8, 0x2a, 0x86, 0x48, 0xce, 0x3d, 3, 1, 7, 3, 0x42, 0];
    URL_SAFE_NO_PAD.encode([&head[..], point].concat())
}

impl Phone {
    pub fn new() -> Self {
        Self { device: new_key(), step_up: new_key() }
    }

    /// What the app sends after it read `qr`, with `code` in place of the one in it.
    pub fn request(&self, qr: &Value, code: &str, name: &str) -> Value {
        let mut request = PairRequest {
            v: 1,
            name: name.into(),
            device_key: info(self.device.public_key().as_ref()),
            step_up_key: info(self.step_up.public_key().as_ref()),
            proof: String::new(),
            device_sig: String::new(),
            step_up_sig: String::new(),
        };
        let statement = request.statement(qr["m"].as_str().unwrap(), qr["f"].as_str().unwrap());
        let sign = |key: &EcdsaKeyPair| URL_SAFE_NO_PAD.encode(key.sign(&SystemRandom::new(), statement.as_bytes()).unwrap());
        request.proof = URL_SAFE_NO_PAD.encode(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, code.as_bytes()), statement.as_bytes()));
        (request.device_sig, request.step_up_sig) = (sign(&self.device), sign(&self.step_up));
        serde_json::to_value(request).unwrap()
    }

    fn right(&self, qr: &Value) -> Value {
        self.request(qr, qr["c"].as_str().unwrap(), "Pixel 9")
    }
}

/// Mode `lan` with a pairing address and a key.
fn ready() -> (Rig, String) {
    let r = rig();
    r.section(json!({"mode": "lan", "address": "192.168.1.5", "pairingAddress": "192.168.1.5"}));
    let key = r.issue();
    (r, key)
}

async fn click(r: &Rig, method: &str) -> Answer {
    let (owner, origin) = (auth(OWNER), format!("http://127.0.0.1:{}", crate::paths::port()));
    send(r, method, "/api/remote/pairing-code", &[("authorization", &owner), ("origin", &origin)], "").await
}

/// Make a code; the content of the QR code.
async fn code(r: &Rig) -> Value {
    let a = click(r, "POST").await;
    assert_eq!(a.0, 200, "{}", a.1);
    serde_json::from_str(a.1["payload"].as_str().unwrap()).unwrap()
}

async fn pair(r: &Rig, key: &str, request: &Value) -> Answer {
    send(r, "POST", "/api/gateway/pair", &[("authorization", &auth(key)), ("x-kagent-source", "192.168.1.77")], &request.to_string()).await
}

fn events(r: &Rig, event: &str) -> Vec<Value> {
    r.notes().into_iter().filter(|n| n["event"] == event).collect()
}

/// Until the Gateway was told this last.
async fn told(g: &Gate, want: impl Fn(&Value) -> bool) {
    for _ in 0..1000 {
        if g.told.lock().unwrap().last().is_some_and(&want) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never told: {:?}", g.told.lock().unwrap());
}

async fn until_over(r: &Rig) {
    for _ in 0..1000 {
        if !r.remote.code_in_force() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the code is still in force");
}

#[tokio::test]
async fn a_phone_that_knows_the_code_is_paired_once() {
    let (mut r, key) = ready();
    let g = gate(&r, &key, None).await;
    let a = click(&r, "POST").await;
    assert_eq!((a.0, &a.1["ttlSec"], a.1.as_object().unwrap().len()), (200, &json!(120), 4));
    let drawn = crate::remote::qr::matrix(a.1["payload"].as_str().unwrap()).unwrap();
    assert!(a.1["qr"] == json!(drawn), "the matrix is that of the payload");
    let qr: Value = serde_json::from_str(a.1["payload"].as_str().unwrap()).unwrap();
    let mut names: Vec<&str> = qr.as_object().unwrap().keys().map(String::as_str).collect();
    names.sort();
    assert_eq!(names, ["c", "f", "h", "k", "m", "n", "p", "ph", "pp", "t", "v"]);
    assert_eq!((&qr["k"], &qr["v"], &qr["h"], &qr["ph"]), (&json!("kagent-pair"), &json!(1), &json!("192.168.1.5"), &json!("192.168.1.5")));
    let secret = qr["c"].as_str().unwrap().to_string();
    let left = qr["t"].as_i64().unwrap() - chrono::Utc::now().timestamp();
    assert!(secret.len() == 32 && (100..=120).contains(&left));
    assert_eq!(r.remote.view().await["pairing"]["wrong"], 0);

    let phone = Phone::new();
    let request = phone.right(&qr);
    let a = pair(&r, &key, &request).await;
    let id = a.1["deviceId"].as_str().unwrap().to_string();
    assert_eq!((a.0, &a.1), (200, &json!({"deviceId": id, "name": "Pixel 9", "machine": qr["m"]})));
    told(&g, |m| m["type"] == "pairing" && m["open"] == false).await;
    {
        let told = g.told.lock().unwrap();
        let list = told.iter().find(|m| m["type"] == "devices").unwrap();
        assert!(list["devices"].as_array().unwrap().contains(&json!({"id": id, "tlsKey": request["deviceKey"]})), "the new list comes before the end of the code");
    }
    // One use: the same request, and another phone with the same code.
    for again in [&request, &Phone::new().right(&qr)] {
        assert_eq!(pair(&r, &key, again).await.code(), (403, "no_code"));
    }
    let view = r.remote.view().await;
    assert_eq!((&view["pairing"], &view["pairingStopped"]), (&Value::Null, &json!(false)));

    let file: Value = serde_json::from_slice(&std::fs::read(r.file("remote-devices.json")).unwrap()).unwrap();
    let held = file["devices"].as_array().unwrap().iter().find(|d| d["id"] == id.as_str()).unwrap();
    assert_eq!((&held["tlsKey"], &held["stepUpKey"], &held["lastSeen"], &file["machine"]), (&request["deviceKey"], &request["stepUpKey"], &Value::Null, &qr["m"]));
    assert_eq!(events(&r, "paired"), [json!({"event": "paired", "device": {"id": id, "name": "Pixel 9"}, "source": "192.168.1.77"})]);
    assert_eq!((events(&r, "pairingCode").len(), events(&r, "pairingClosed")), (1, vec![json!({"event": "pairingClosed", "cause": "paired"})]));
    let text = r.audit_text();
    for hidden in [&secret, request["deviceKey"].as_str().unwrap(), request["proof"].as_str().unwrap(), request["deviceSig"].as_str().unwrap()] {
        assert!(!text.contains(hidden), "the audit log holds {hidden}");
    }
    let mut notice = false;
    while let Ok(e) = r.events.try_recv() {
        let e = serde_json::to_string(&e).unwrap();
        assert!(!e.contains(&secret));
        notice |= e.contains("A phone was paired: Pixel 9. Not you?");
    }
    assert!(notice, "the owner is told");
}

#[tokio::test]
async fn a_code_is_made_by_the_owners_click_only() {
    let (r, key) = ready();
    let _g = gate(&r, &key, None).await;
    let (owner, gateway) = (auth(OWNER), auth(&key));
    for method in ["POST", "DELETE"] {
        let path = "/api/remote/pairing-code";
        assert_eq!(send(&r, method, path, &[("authorization", &owner)], "").await.code(), (403, "not_the_window"), "the token alone, as a program has it");
        assert_eq!(send(&r, method, path, &[("authorization", &owner), ("origin", "https://evil.example")], "").await.code(), (403, "not_the_window"));
        assert_eq!(send(&r, method, path, &[("authorization", &gateway), ("x-kagent-device", PHONE)], "").await.code(), (403, "machine_only"));
        assert_eq!(send(&r, method, path, &[], "").await.0, 401);
    }
    assert!(!r.remote.code_in_force() && events(&r, "pairingCode").is_empty());
    assert_eq!(send(&r, "POST", "/api/gateway/pair", &[("authorization", &owner)], "{}").await.0, 401, "the exchange is the Gateway's");
}

#[tokio::test]
async fn each_condition_has_its_sentence() {
    let (r, key) = ready();
    let refused = |a: Answer| {
        assert_eq!(a.code(), (409, "conflict"));
        a.1["error"]["message"].as_str().unwrap().to_string()
    };
    assert_eq!(refused(click(&r, "POST").await), "the Gateway is not running: the Gateway is not connected");
    r.section(json!({"mode": "off"}));
    assert_eq!(refused(click(&r, "POST").await), "turn remote access on first");
    // An empty pairing address is the address itself in `lan`, and none in the other two modes.
    r.mode(json!("vpn"));
    let daemon = served(&r).await;
    let mut vpn = dial(&daemon, &auth(&key)).await.unwrap();
    let mut as_vpn = hello();
    as_vpn["mode"] = json!("vpn");
    say(&mut vpn, as_vpn).await;
    assert_eq!(read(&mut vpn).await.unwrap()["type"], "devices");
    assert_eq!(refused(click(&r, "POST").await), "set a pairing address: a phone is paired in your home network only");
    drop(vpn);
    r.section(json!({"mode": "lan", "address": "192.168.1.5", "pairingAddress": "192.168.1.5"}));
    let g = gate(&r, &key, Some("address in use")).await;
    assert_eq!(refused(click(&r, "POST").await), "the pairing listener cannot open: address in use");
    drop(g);
    let _g = gate(&r, &key, None).await;
    r.list(|f| f.devices.extend((1..10).map(|n| device(&format!("d_0000001{n}"), "x"))));
    assert_eq!(refused(click(&r, "POST").await), "10 phones are paired: revoke one first");
    assert!(!r.remote.code_in_force() && events(&r, "pairingCode").is_empty());
}

#[tokio::test]
async fn five_wrong_codes_stop_pairing_until_the_owner_makes_a_new_one() {
    let (r, key) = ready();
    let g = gate(&r, &key, None).await;
    let qr = code(&r).await;
    let phone = Phone::new();
    let guess = phone.request(&qr, &"A".repeat(32), "Pixel 9");
    // The right proof with signatures of other keys counts as well.
    let mut forged = phone.right(&qr);
    forged["deviceSig"] = Phone::new().right(&qr)["deviceSig"].clone();
    for (n, (request, code)) in [(&guess, "wrong_code"), (&forged, "wrong_key"), (&guess, "wrong_code"), (&guess, "wrong_code")].into_iter().enumerate() {
        assert_eq!(pair(&r, &key, request).await.code(), (403, code));
        assert_eq!(r.remote.view().await["pairing"]["wrong"], n as u64 + 1);
    }
    assert_eq!(pair(&r, &key, &guess).await.code(), (403, "locked"));
    assert_eq!(pair(&r, &key, &phone.right(&qr)).await.code(), (403, "no_code"), "the right code comes too late");
    told(&g, |m| m["open"] == false).await;
    let view = r.remote.view().await;
    assert_eq!((&view["pairing"], &view["pairingStopped"]), (&Value::Null, &json!(true)));
    let refused = events(&r, "pairingRefused");
    assert_eq!(refused[4], json!({"event": "pairingRefused", "code": "locked", "wrong": 5, "source": "192.168.1.77"}));
    assert_eq!(events(&r, "pairingClosed"), [json!({"event": "pairingClosed", "cause": "locked"})]);
    assert!(!r.audit_text().contains(qr["c"].as_str().unwrap()));
    // The phone that was paired before is untouched all the while.
    assert_eq!(send(&r, "GET", "/api/state", &[("authorization", &auth(&key)), ("x-kagent-device", PHONE)], "").await.0, 200);

    let qr = code(&r).await;
    assert_eq!(r.remote.view().await["pairingStopped"], false);
    assert_eq!(pair(&r, &key, &phone.right(&qr)).await.0, 200, "a new code starts again");
}

#[tokio::test]
async fn a_request_for_anything_else_than_what_the_daemon_knows_is_a_wrong_code() {
    let (r, key) = ready();
    let _g = gate(&r, &key, None).await;
    let qr = code(&r).await;
    let phone = Phone::new();
    let elsewhere = |field: &str, value: &str| {
        let mut other = qr.clone();
        other[field] = json!(value);
        phone.right(&other)
    };
    assert_eq!(pair(&r, &key, &elsewhere("f", &"B".repeat(43))).await.code(), (403, "wrong_code"), "a phone that saw another Gateway");
    assert_eq!(pair(&r, &key, &elsewhere("m", "m_0000000000000000")).await.code(), (403, "wrong_code"));
    // A Gateway or a man in the middle that puts a key or a name of its own in.
    let mut swapped = phone.right(&qr);
    swapped["deviceKey"] = json!(info(new_key().public_key().as_ref()));
    assert_eq!(pair(&r, &key, &swapped).await.code(), (403, "wrong_code"));
    // The lock would end this code: the other two go with a new one.
    assert_eq!(r.remote.view().await["pairing"]["wrong"], 3);
    let qr = code(&r).await;
    let mut swapped = phone.right(&qr);
    swapped["stepUpKey"] = json!(info(new_key().public_key().as_ref()));
    assert_eq!(pair(&r, &key, &swapped).await.code(), (403, "wrong_code"), "the key that will answer for the owner");
    let mut renamed = phone.right(&qr);
    renamed["name"] = json!("Another");
    assert_eq!(pair(&r, &key, &renamed).await.code(), (403, "wrong_code"));
}

#[tokio::test]
async fn a_malformed_request_is_refused_and_counts_for_nothing() {
    let (r, key) = ready();
    let _g = gate(&r, &key, None).await;
    let qr = code(&r).await;
    let phone = Phone::new();
    let with = |field: &str, value: Value| {
        let mut request = phone.right(&qr);
        request[field] = value;
        request
    };
    let mut off_curve = phone.device.public_key().as_ref().to_vec();
    off_curve[64] ^= 1;
    let mut other_kind = URL_SAFE_NO_PAD.decode(info(phone.device.public_key().as_ref())).unwrap();
    other_kind[22] = 8;
    for bad in [
        json!({}),
        json!("x"),
        with("v", json!(2)),
        with("name", json!("a\nb")),
        with("code", qr["c"].clone()),
        with("deviceKey", json!(info(&off_curve))),
        with("stepUpKey", json!(info(&[0u8; 65]))),
        with("deviceKey", json!(URL_SAFE_NO_PAD.encode(other_kind))),
        with("stepUpKey", phone.right(&qr)["deviceKey"].clone()),
    ] {
        assert_eq!(pair(&r, &key, &bad).await.code(), (400, "invalid_input"), "{bad}");
    }
    assert!(pair(&r, &key, &with("name", json!("x".repeat(9000)))).await.0 == 413);
    assert_eq!(r.remote.view().await["pairing"]["wrong"], 0);
    assert_eq!(events(&r, "pairingRefused"), [json!({"event": "pairingRefused", "code": "invalid_input", "count": 1})], "one line a minute");
    assert_eq!(pair(&r, &key, &phone.right(&qr)).await.0, 200);
    // The same keys once more, with a new code.
    let qr = code(&r).await;
    assert_eq!(pair(&r, &key, &phone.right(&qr)).await.code(), (409, "conflict"));
    let mut mixed = Phone::new();
    mixed.step_up = phone.device;
    assert_eq!(pair(&r, &key, &mixed.right(&qr)).await.code(), (409, "conflict"), "a known key in the other place");
    r.list(|f| f.devices.extend((1..9).map(|n| device(&format!("d_0000001{n}"), "x"))));
    let eleventh = pair(&r, &key, &Phone::new().right(&qr)).await;
    assert_eq!((eleventh.code(), r.remote.devices.count()), ((409, "conflict"), 10));
    assert!(r.remote.code_in_force(), "the code was not used");
}

#[tokio::test]
async fn a_code_ends_by_time_by_the_owner_by_a_new_one_and_with_the_gateway() {
    let (r, key) = ready();
    let g = gate(&r, &key, None).await;
    let phone = Phone::new();
    let cause = |r: &Rig| events(r, "pairingClosed").pop().unwrap()["cause"].clone();

    let first = code(&r).await;
    let second = code(&r).await;
    assert_eq!((cause(&r), first["c"] == second["c"]), (json!("replaced"), false));
    assert_eq!(pair(&r, &key, &phone.right(&first)).await.code(), (403, "wrong_code"), "the code before");
    assert_eq!((click(&r, "DELETE").await.0, cause(&r)), (204, json!("ended")));
    assert_eq!(pair(&r, &key, &phone.right(&second)).await.code(), (403, "no_code"));
    assert_eq!(click(&r, "DELETE").await.0, 204, "also when there is none");
    assert_eq!(events(&r, "pairingClosed").len(), 2);

    // The pairing listener closed by itself.
    code(&r).await;
    g.say.send(json!({"type": "pairingState", "open": false})).unwrap();
    until_over(&r).await;
    assert_eq!(cause(&r), "lost");
    code(&r).await;
    drop(g);
    until_over(&r).await;
    assert_eq!((cause(&r), &r.remote.view().await["pairing"]), (json!("lost"), &Value::Null));

    // The answer to the owner's click says it already.
    let g = gate(&r, &key, None).await;
    code(&r).await;
    r.remote.save(json!({"mode": "off"})).unwrap();
    assert!(!r.remote.code_in_force() && r.remote.gateway().is_none(), "remote access was turned off");
    r.remote.save(json!({"mode": "lan"})).unwrap();
    drop(g);

    let _g = gate(&r, &key, None).await;
    let late = code(&r).await;
    let request = serde_json::to_vec(&phone.right(&late)).unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(119)).await;
    assert!(r.remote.code_in_force());
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(!r.remote.code_in_force());
    let refused = r.remote.pair(&request, None).unwrap_err();
    assert_eq!((refused.0.as_u16(), refused.1), (403, "no_code"), "an expired code, before anything else is looked at");
    r.remote.delete_code();
    assert_eq!(cause(&r), "expired");
}

#[tokio::test]
async fn a_code_ends_when_the_window_goes_out_of_sight_also_one_that_is_being_made() {
    use crate::appwin::{AppWindows, Mode};
    let (r, key) = ready();
    let windows = AppWindows::new(r.dir.path(), 7878);
    r.remote.follow_window(&windows);
    let g = gate(&r, &key, None).await;
    let qr = code(&r).await;
    windows.note_hidden(Mode::Compact, Mode::Full);
    assert!(r.remote.code_in_force(), "another size is no end");
    windows.note_hidden(Mode::Full, Mode::Hidden);
    assert!(!r.remote.code_in_force());
    told(&g, |m| m["type"] == "pairing" && m["open"] == false).await;
    assert_eq!(events(&r, "pairingClosed").pop().unwrap()["cause"], "ended");
    assert_eq!(pair(&r, &key, &Phone::new().right(&qr)).await.code(), (403, "no_code"));
    drop(g);

    let daemon = served(&r).await;
    let mut ws = standing(&daemon, &key).await;
    let remote = r.remote.clone();
    let making = tokio::spawn(async move { remote.make_code().await.map(|made| made.expires_at) });
    let opens = async |ws: &mut _, open: bool| loop {
        let message = read(ws).await.expect("the control connection stands");
        if message["type"] == "pairing" && message["open"] == open {
            return;
        }
    };
    opens(&mut ws, true).await;
    windows.note_hidden(Mode::Full, Mode::Hidden);
    say(&mut ws, json!({"type": "pairingState", "open": true, "error": null})).await;
    assert_eq!(making.await.unwrap().unwrap_err(), "the code was ended before it was shown");
    opens(&mut ws, false).await;
    assert!(!r.remote.code_in_force());
}
