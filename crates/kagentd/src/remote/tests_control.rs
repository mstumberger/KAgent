//! The control connection from the daemon's side (remote.md section 6.3), the settings route (3.2) and the view (6.5).

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

use super::tests::{rig, Rig, OLD_PHONE, PHONE};
use super::tests_door::{app, auth, send, OWNER};
use super::*;

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
const PRINT: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// The daemon's routes on a loopback port, until the test ends.
pub struct Served {
    pub at: String,
    task: JoinHandle<std::io::Result<()>>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub async fn served(r: &Rig) -> Served {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (at, app) = (listener.local_addr().unwrap().to_string(), app(r));
    Served { at, task: tokio::spawn(async move { axum::serve(listener, app).await }) }
}

pub async fn dial(s: &Served, bearer: &str) -> Result<Socket, u16> {
    let mut req = format!("ws://{}/api/gateway/control", s.at).into_client_request().unwrap();
    req.headers_mut().insert("authorization", bearer.parse().unwrap());
    match connect_async(req).await {
        Ok((ws, _)) => Ok(ws),
        Err(Error::Http(res)) => Err(res.status().as_u16()),
        Err(e) => panic!("{e}"),
    }
}

pub async fn say(ws: &mut Socket, message: Value) {
    ws.send(Message::text(message.to_string())).await.unwrap();
}

/// The next message of the daemon; `None`: it closed.
pub async fn read(ws: &mut Socket) -> Option<Value> {
    let next = async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(t))) => return Some(serde_json::from_str(&t).unwrap()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), next).await.expect("the daemon says nothing and does not close")
}

pub fn hello() -> Value {
    json!({"type": "hello", "version": "0.1.0", "mode": "lan", "address": "192.168.1.5", "port": 7443, "advertise": "192.168.1.5", "fingerprint": PRINT, "pid": 1})
}

/// A Gateway that was taken: its socket after the device list.
pub async fn standing(s: &Served, key: &str) -> Socket {
    let mut ws = dial(s, &auth(key)).await.unwrap();
    say(&mut ws, hello()).await;
    assert_eq!(read(&mut ws).await.expect("the hello was not taken")["type"], "devices");
    ws
}

/// The view's `gateway`, when it has this state: the daemon sees the end of a socket a moment after the client.
pub async fn until_state(r: &Rig, state: &str) -> Value {
    for _ in 0..1000 {
        let view = r.remote.view().await;
        if view["gateway"]["state"] == state {
            return view["gateway"].clone();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the state never was {state}: {}", r.remote.view().await["gateway"]);
}

#[tokio::test]
async fn the_gateway_is_told_the_devices_and_shown_as_running() {
    let r = rig();
    let key = r.issue();
    let s = served(&r).await;
    assert_eq!(dial(&s, &auth(OWNER)).await.err(), Some(401), "the owner's token");
    assert_eq!(dial(&s, &auth(&format!("gk_{}", "0".repeat(64)))).await.err(), Some(401));
    let mut ws = dial(&s, &auth(&key)).await.unwrap();
    assert!(r.remote.gateway().is_none(), "nothing stands before the hello");
    say(&mut ws, hello()).await;
    assert_eq!(read(&mut ws).await.unwrap(), json!({"type": "devices", "devices": [{"id": PHONE, "tlsKey": "tls"}], "revoked": [OLD_PHONE]}));
    let g = until_state(&r, "running").await;
    assert_eq!((&g["address"], &g["port"], &g["fingerprint"], &g["status"]), (&json!("192.168.1.5"), &json!(7443), &json!(PRINT), &Value::Null));
    let started = r.notes().into_iter().find(|n| n["event"] == "started").unwrap();
    assert_eq!(started, json!({"event": "started", "mode": "lan", "address": "192.168.1.5", "port": 7443, "fingerprint": PRINT, "public": false}));
    say(&mut ws, json!({"type": "refusedHandshakes", "count": 3, "sources": 2, "since": "2027-01-10T19:02:11Z"})).await;
    drop(ws);
    until_state(&r, "lost").await;
    let notes = r.notes();
    assert_eq!(notes[notes.len() - 2], json!({"event": "refusedHandshakes", "count": 3, "sources": 2, "since": "2027-01-10T19:02:11Z"}));
    assert_eq!(notes[notes.len() - 1], json!({"event": "stopped", "status": null, "sentence": "the connection to the Gateway was lost"}));
}

#[tokio::test]
async fn a_hello_that_is_not_of_the_settings_in_force_is_not_taken() {
    let r = rig();
    let key = r.issue();
    let s = served(&r).await;
    let with = |k: &str, v: Value| {
        let mut h = hello();
        h[k] = v;
        h
    };
    for bad in [
        with("mode", json!("public")),
        with("address", json!("192.168.1.6")),
        with("port", json!(7445)),
        with("advertise", json!("elsewhere")),
        with("fingerprint", json!("short")),
        with("version", json!("a\nb")),
        with("extra", json!(1)),
        json!({"type": "pairingState", "open": true}),
        json!("hello"),
    ] {
        let mut ws = dial(&s, &auth(&key)).await.unwrap();
        say(&mut ws, bad.clone()).await;
        assert_eq!(read(&mut ws).await, None, "{bad}");
        assert!(r.remote.gateway().is_none(), "{bad}");
    }
    assert!(!r.audit_text().contains("started"));
}

#[tokio::test]
async fn one_at_a_time_and_the_second_closes_the_first() {
    let r = rig();
    let key = r.issue();
    let s = served(&r).await;
    let mut first = standing(&s, &key).await;
    let mut second = standing(&s, &key).await;
    assert_eq!(read(&mut first).await, None);
    // The end of the first does not end the second.
    until_state(&r, "running").await;
    assert!(r.remote.tell_gateway(kagent_core::remote::wire::ToGateway::Pairing { open: false, until: None }).is_some());
    assert_eq!(read(&mut second).await.unwrap()["type"], "pairing");
    // A message of no table ends it.
    say(&mut second, json!({"type": "letMeIn"})).await;
    assert_eq!(read(&mut second).await, None);
}

#[tokio::test]
async fn the_end_of_the_key_or_a_change_of_the_mode_closes_it() {
    let r = rig();
    let s = served(&r).await;
    let key = r.issue();
    let mut ws = standing(&s, &key).await;
    r.remote.revoke_key().await.unwrap();
    assert_eq!(read(&mut ws).await, None);
    assert_eq!(dial(&s, &auth(&key)).await.err(), Some(401));
    let key = r.issue();
    let mut ws = standing(&s, &key).await;
    // What the Gateway does not use leaves it alone.
    assert_eq!(r.remote.save(json!({"push": {"longTurnSec": 90}})), Ok(false));
    assert!(r.remote.gateway().is_some());
    r.remote.save(json!({"mode": "off"})).unwrap();
    assert_eq!(read(&mut ws).await, None);
    assert_eq!(dial(&s, &auth(&key)).await.err(), Some(403), "remote_off");
    assert_eq!(until_state(&r, "off").await["sentence"], Value::Null);
}

#[tokio::test]
async fn the_settings_are_checked_saved_and_applied() {
    let r = rig();
    let owner = auth(OWNER);
    let origin = format!("http://127.0.0.1:{}", crate::paths::port());
    let window = [("authorization", owner.as_str()), ("origin", origin.as_str())];
    let put = |body: Value| {
        let (r, window) = (&r, &window);
        async move { send(r, "PUT", "/api/remote/settings", window, &body.to_string()).await }
    };
    let held = || r.settings.read().unwrap().extra["remote"].clone();
    let before = held();
    assert_eq!(send(&r, "PUT", "/api/remote/settings", &window[..1], r#"{"mode": "off"}"#).await.code(), (403, "not_the_window"));
    for (body, sentence) in [
        (json!({"mode": "vpn"}), "refused: there is no Gateway key: issue one in Settings -> Remote access."),
        (json!({"mode": "public"}), "refused: mode public needs the acknowledgement: publicAcknowledgement is missing or not the exact sentence."),
        (json!({"address": "8.8.8.8"}), "refused: 8.8.8.8 is a public address. Mode lan takes private addresses only."),
        (json!({"port": 7878}), "refused: port 7878 is already used by the daemon in the settings."),
        (json!([]), "the body is a part of the remote-access settings: an object"),
    ] {
        let a = put(body.clone()).await;
        assert_eq!((a.code(), a.1["error"]["message"].as_str().unwrap()), ((400, "invalid_input"), sentence), "{body}");
    }
    assert_eq!(put(json!({"mode": "off", "allowAll": true})).await.0, 400, "an unknown key, in mode off too");
    assert!(held() == before && !r.file("settings.json").exists() && r.unit.asked.lock().unwrap().is_empty(), "nothing was saved or started");

    r.remote.issue_key().unwrap();
    let a = put(json!({"mode": "vpn", "pairingAddress": "10.0.0.2"})).await;
    assert_eq!((a.0, &a.1["settings"]["mode"], &a.1["settings"]["address"], &a.1["settings"]["port"]), (200, &json!("vpn"), &json!("192.168.1.5"), &json!(7443)));
    let file: Value = serde_json::from_slice(&std::fs::read(r.file("settings.json")).unwrap()).unwrap();
    assert_eq!(file["remote"], held(), "the file the Gateway reads");
    let note = r.notes().pop().unwrap();
    assert_eq!(note, json!({"event": "settings", "mode": "vpn", "address": "192.168.1.5", "port": 7443, "changed": ["mode", "pairingAddress"]}));
    assert_eq!(*r.unit.asked.lock().unwrap(), ["enable kagent-gateway.service", "restart kagent-gateway.service"]);

    r.unit.asked.lock().unwrap().clear();
    *r.unit.fails.lock().unwrap() = Some("systemctl disable ended with status 5".into());
    assert_eq!(put(json!({"mode": "off"})).await.1["gateway"]["state"], "off");
    assert_eq!(*r.unit.asked.lock().unwrap(), ["disable --now kagent-gateway.service"]);
    let a = put(json!({"mode": "lan"})).await;
    assert_eq!((&a.1["gateway"]["state"], &a.1["gateway"]["sentence"]), (&json!("refused"), &json!("systemctl disable ended with status 5")), "saved, and the failure is shown");
    assert_eq!(held()["mode"], "lan");
}

#[tokio::test]
async fn the_view_says_how_the_gateway_ended() {
    let r = rig();
    assert_eq!(r.remote.view().await["gateway"]["status"], 22, "no key");
    r.issue();
    for (shown, state, status, sentence) in [
        ("ActiveState=failed\nExecMainStatus=24\n", "refused", json!(24), "refused: KAgent does not accept this Gateway key: issue a new one in Settings -> Remote access."),
        ("ActiveState=failed\nExecMainStatus=23\n", "refused", json!(23), "refused: cannot listen on 192.168.1.5:7443: the address is not of this machine or the port is taken."),
        ("ActiveState=activating\nExecMainStatus=26\n", "starting", json!(26), "refused: KAgent does not answer on 127.0.0.1:7878."),
        ("ActiveState=inactive\nExecMainStatus=0\n", "lost", json!(0), "the Gateway was stopped"),
        ("ActiveState=failed\nExecMainStatus=1\n", "refused", json!(1), "the Gateway ended with status 1"),
        ("nonsense", "lost", Value::Null, "the Gateway is not connected"),
    ] {
        *r.unit.shows.lock().unwrap() = shown.into();
        let g = r.remote.view().await["gateway"].clone();
        assert_eq!((&g["state"], &g["status"], g["sentence"].as_str().unwrap()), (&json!(state), &status, sentence), "{shown}");
    }
    r.section(json!({"mode": "lan", "address": "8.8.8.8"}));
    assert_eq!(r.remote.view().await["gateway"]["status"], 16);
    let text = r.remote.view().await.to_string();
    assert!(!text.contains("gk_") && !text.contains("hash"), "{text}");
}
