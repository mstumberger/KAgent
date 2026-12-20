//! The doors of Home Assistant through the REAL daemon (home-assistant.md sections 3 and 8): the debug binary of this build under a temporary
//! `KAGENT_HOME` on a spare port, with the address pointed at a fake Home Assistant (written from the documentation, not recorded) that
//! records every request with its `Authorization` header. The token goes in by the owner's route only (no token, an agent token or a
//! capture key is refused), no answer, setting, state or log line ever holds it, an outside agent cannot call the `home` tool, and Test
//! sends exactly the documented reads with the token in the header. The owner's daemon on 7878 is never touched.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.DOOR-TEST-HOME-TOKEN-9876543210.sig";

struct Daemon {
    child: Child,
    home: PathBuf,
    port: u16,
}

impl Drop for Daemon {
    /// The daemon runs in a process group of its own: the group is stopped by its id. Never a process by its name.
    fn drop(&mut self) {
        let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", self.child.id())]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn spare_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// `METHOD path auth=<Authorization header>` of every request.
type Seen = Arc<Mutex<Vec<String>>>;

fn answer(method: &str, path: &str) -> (u16, Value) {
    match (method, path) {
        ("GET", "/api/") => (200, json!({"message": "API running."})),
        ("GET", "/api/config") => (200, json!({"location_name": "Home", "version": "2026.10.0", "unit_system": {"temperature": "°C"}, "state": "RUNNING"})),
        ("GET", "/api/states") => (200, json!([{"entity_id": "light.kitchen", "state": "off", "attributes": {"friendly_name": "Kitchen lamp"}}, {"entity_id": "sun.sun", "state": "below_horizon", "attributes": {"friendly_name": "Sun"}}])),
        _ => (404, json!({})),
    }
}

fn serve(listener: TcpListener, seen: Seen) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let (mut length, mut auth) = (0usize, String::new());
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
                let lower = h.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("authorization:") {
                    auth = h["authorization:".len()..].trim().to_string();
                }
            }
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let mut words = line.split_whitespace();
            let (method, path) = (words.next().unwrap_or("").to_string(), words.next().unwrap_or("").to_string());
            seen.lock().unwrap().push(format!("{method} {path} auth={auth}"));
            let (status, out) = if auth == format!("Bearer {TOKEN}") { answer(&method, &path) } else { (401, json!({})) };
            let text = out.to_string();
            let mut s: TcpStream = stream;
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
        }
    });
}

fn start(home: &PathBuf) -> Daemon {
    let port = spare_port();
    let child = Command::new(env!("CARGO_BIN_EXE_kagentd"))
        .arg("serve")
        .env("KAGENT_HOME", home)
        .env("KAGENT_PORT", port.to_string())
        .env("KAGENT_NO_TRAY", "1")
        .env("KAGENT_NO_NOTIFY", "1")
        .env("KAGENT_PRIV", "/nonexistent/kagent-priv")
        .env("KAGENT_FAKE_CODER_BIN", "/nonexistent/kagent-coder")
        .env("KAGENT_FAKE_OLLAMA", format!("http://127.0.0.1:{}", spare_port()))
        .env_remove("KAGENT_KEYRING")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .expect("the debug binary of this build starts");
    Daemon { child, home: home.clone(), port }
}

struct Api {
    base: String,
    token: String,
    http: reqwest::Client,
}

impl Api {
    async fn send(&self, method: reqwest::Method, path: &str, bearer: Option<&str>, body: Value) -> (u16, String) {
        let mut r = self.http.request(method, format!("{}{path}", self.base)).json(&body);
        if let Some(b) = bearer {
            r = r.bearer_auth(b);
        }
        let resp = r.send().await.unwrap();
        let status = resp.status().as_u16();
        (status, resp.text().await.unwrap_or_default())
    }

    async fn owner(&self, method: reqwest::Method, path: &str, body: Value) -> Value {
        let (status, out) = self.send(method, path, Some(&self.token), body).await;
        assert!((200..300).contains(&status), "{path}: {status} {out}");
        assert!(!out.contains("DOOR-TEST-HOME-TOKEN"), "{path} answered with the token: {out}");
        serde_json::from_str(&out).unwrap_or(Value::Null)
    }
}

#[tokio::test]
async fn the_token_goes_in_by_the_owners_door_only_and_comes_out_nowhere() {
    let home = std::env::temp_dir().join(format!("kagent-home-route-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let seen: Seen = Default::default();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ha = format!("http://{}", listener.local_addr().unwrap());
    serve(listener, seen.clone());
    let d = start(&home);
    let token_file = home.join("config/token");
    let started = Instant::now();
    let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap();
    let mut api = None;
    while started.elapsed() < Duration::from_secs(60) {
        if let Ok(token) = std::fs::read_to_string(&token_file) {
            let a = Api { base: format!("http://127.0.0.1:{}", d.port), token: token.trim().to_string(), http: http.clone() };
            if a.send(reqwest::Method::GET, "/api/state", Some(&a.token), Value::Null).await.0 == 200 {
                api = Some(a);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let api = api.expect("the daemon answered within a minute");

    // Off by default; a plain-http address that is not at home is refused; the loopback fake is taken.
    let view = api.owner(reqwest::Method::GET, "/api/home-assistant", Value::Null).await;
    assert_eq!((view["enabled"].as_bool(), view["hasToken"].as_bool()), (Some(false), Some(false)), "{view}");
    let (status, out) = api.send(reqwest::Method::PUT, "/api/settings", Some(&api.token), json!({"home": {"url": "http://ha.example.org:8123"}})).await;
    assert_eq!(status, 400, "{out}");
    api.owner(reqwest::Method::PUT, "/api/settings", json!({"home": {"url": ha}})).await;

    // Every door but the owner's is refused, and nothing reaches Home Assistant.
    let agent = api.owner(reqwest::Method::POST, "/api/agent-tokens", json!({"name": "walker"})).await;
    let agent_token = agent["token"].as_str().expect("the agent token, shown once").to_string();
    for (who, bearer, want) in [("no token", None, 401), ("an agent token", Some(agent_token.as_str()), 403), ("a capture key", Some("ck_0123456789abcdef0123456789abcdef"), 401)] {
        let (status, out) = api.send(reqwest::Method::PUT, "/api/home-assistant/token", bearer, json!({"token": TOKEN})).await;
        assert_eq!(status, want, "{who}: {out}");
        let (status, _) = api.send(reqwest::Method::POST, "/api/home-assistant/test", bearer, Value::Null).await;
        assert_eq!(status, want, "{who}: test");
    }
    let (status, out) = api.send(reqwest::Method::PUT, "/api/home-assistant/token", Some(&api.token), json!({"token": TOKEN, "url": "http://elsewhere"})).await;
    assert_eq!(status, 422, "a body with an unknown field: {out}");
    assert!(seen.lock().unwrap().is_empty(), "a refused door reached Home Assistant: {:?}", seen.lock().unwrap());

    // The owner's token: stored, never shown.
    let view = api.owner(reqwest::Method::PUT, "/api/home-assistant/token", json!({"token": TOKEN})).await;
    assert_eq!(view["hasToken"], true, "{view}");
    let test = api.owner(reqwest::Method::POST, "/api/home-assistant/test", Value::Null).await;
    assert_eq!((test["ok"].as_bool(), test["version"].as_str(), test["entities"].as_u64()), (Some(true), Some("2026.10.0"), Some(2)), "{test}");
    let got = seen.lock().unwrap().clone();
    let bearer = format!("auth=Bearer {TOKEN}");
    assert_eq!(got, [format!("GET /api/ {bearer}"), format!("GET /api/config {bearer}"), format!("GET /api/states {bearer}")], "exactly the documented reads, the token in the header");

    // An outside agent never gets the tool, on.
    api.owner(reqwest::Method::PUT, "/api/settings", json!({"home": {"enabled": true}})).await;
    let (status, out) = api.send(reqwest::Method::POST, "/api/agent/call", Some(&agent_token), json!({"tool": "home", "input": {"action": "list"}})).await;
    assert!(status == 403 || status == 404, "an outside agent called home: {status} {out}");
    assert_eq!(seen.lock().unwrap().len(), 3, "the agent's call reached Home Assistant");

    // Nowhere: the state, the settings view, the settings file, the log.
    for path in ["/api/state", "/api/home-assistant"] {
        api.owner(reqwest::Method::GET, path, Value::Null).await;
    }
    let settings = std::fs::read_to_string(home.join("config/settings.json")).unwrap();
    assert!(settings.contains("\"home\"") && !settings.contains("DOOR-TEST-HOME-TOKEN"), "settings.json");
    let secret = std::fs::read_to_string(home.join("config/home-assistant.secret")).unwrap();
    assert_eq!(secret, format!("{ha}\n{TOKEN}"), "kept with its origin, in the 0600 file of this home");
    let logs = home.join("data/logs");
    for entry in std::fs::read_dir(&logs).into_iter().flatten().flatten() {
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        assert!(!text.contains("DOOR-TEST-HOME-TOKEN"), "the log {} holds the token", entry.path().display());
    }
    // Cleared: gone, and Test says so without a request.
    let view = api.owner(reqwest::Method::DELETE, "/api/home-assistant/token", Value::Null).await;
    assert_eq!(view["hasToken"], false);
    let test = api.owner(reqwest::Method::POST, "/api/home-assistant/test", Value::Null).await;
    assert_eq!(test["ok"], false, "{test}");
    assert_eq!(seen.lock().unwrap().len(), 3);
    drop(d);
}
