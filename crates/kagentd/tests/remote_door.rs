//! Remote access through the REAL daemon (remote.md sections 3, 6 and 13, scenario S-remote-02): the debug binary of this build under a
//! temporary `KAGENT_HOME` on a spare port. The list of Paired devices is written before the start, because pairing is a later part.
//! The owner's daemon on 7878 is never touched.

use std::collections::BTreeMap;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use futures::StreamExt;
use reqwest::Method;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

mod common;

const PHONE: &str = "d_1a2b3c4d";
const OTHER: &str = "d_5e6f7a8b";
const OLD: &str = "d_00000001";
/// Ten refusals in a row unpair a device (section 8.4), so the rows that count are asked by several.
const ASKERS: [&str; 4] = ["d_000000a1", "d_000000a2", "d_000000a3", "d_000000a4"];

struct Daemon {
    child: Child,
    home: tempfile::TempDir,
    base: String,
    port: u16,
    token: String,
    http: reqwest::Client,
}

impl Drop for Daemon {
    /// The daemon runs in a process group of its own: the group is stopped by its id. Never a process by its name.
    fn drop(&mut self) {
        let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", self.child.id())]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spare_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// A daemon whose `config/` holds `files` before its start.
async fn start(files: &[(&str, Value)]) -> Daemon {
    start_program(Path::new(env!("CARGO_BIN_EXE_kagentd")), files).await
}

async fn start_program(program: &Path, files: &[(&str, Value)]) -> Daemon {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("config")).unwrap();
    for (name, value) in files {
        std::fs::write(home.path().join("config").join(name), value.to_string()).unwrap();
    }
    let port = spare_port();
    let child = Command::new(program)
        .arg("serve")
        .current_dir(home.path())
        .env("KAGENT_HOME", home.path())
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
    let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap();
    let mut d = Daemon { child, base: format!("http://127.0.0.1:{port}"), port, token: String::new(), http, home };
    d.token = common::ready_token(&d.http, port, &d.config("token"), Duration::from_secs(60)).await.expect("the daemon answered within a minute");
    d
}

async fn start_with_remote() -> Daemon {
    start_program_with_remote(Path::new(env!("CARGO_BIN_EXE_kagentd"))).await
}

async fn start_program_with_remote(program: &Path) -> Daemon {
    let device = |id: &str, name: &str| json!({"id": id, "name": name, "tlsKey": "t", "stepUpKey": "s", "pairedAt": "2026-12-27T10:00:00Z", "lastSeen": "2026-12-27T10:00:00Z"});
    let mut paired = vec![device(PHONE, "Pixel"), device(OTHER, "Tablet")];
    paired.extend(ASKERS.map(|id| device(id, "Asker")));
    let devices = json!({"schemaVersion": 1, "machine": "desk", "devices": paired, "revoked": [{"id": OLD, "name": "Old", "at": "2026-12-27T10:00:00Z", "cause": "window"}]});
    start_program(program, &[("settings.json", json!({"remote": {"mode": "lan", "address": "192.168.1.5"}})), ("remote-devices.json", devices)]).await
}

impl Daemon {
    fn config(&self, name: &str) -> std::path::PathBuf {
        self.home.path().join("config").join(name)
    }

    async fn send(&self, method: Method, path: &str, headers: &[(&str, &str)], body: Value) -> (u16, Value) {
        let mut req = self.http.request(method, format!("{}{path}", self.base)).json(&body);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        let text = res.text().await.unwrap_or_default();
        assert!(!text.contains("gk_"), "{path} answers with a Gateway key");
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn window(&self, method: Method, path: &str, body: Value) -> (u16, Value) {
        self.send(method, path, &[("authorization", &format!("Bearer {}", self.token)), ("origin", &self.base)], body).await
    }

    async fn phone(&self, key: &str, method: Method, path: &str, body: Value) -> (u16, String) {
        self.device(PHONE, key, method, path, body).await
    }

    async fn device(&self, id: &str, key: &str, method: Method, path: &str, body: Value) -> (u16, String) {
        let (status, out) = self.send(method, path, &[("authorization", &format!("Bearer {key}")), ("x-kagent-device", id)], body).await;
        (status, out["error"]["code"].as_str().unwrap_or("").to_string())
    }

    async fn issue(&self) -> String {
        let (status, out) = self.window(Method::POST, "/api/remote/key", json!({})).await;
        assert_eq!((status, &out["key"]["issued"]), (200, &json!(true)), "{out}");
        std::fs::read_to_string(self.config("gateway/gateway-key.secret")).unwrap()
    }

    /// Every file of `config/` with its bytes.
    fn config_files(&self) -> BTreeMap<String, Vec<u8>> {
        let mut out = BTreeMap::new();
        each_file(&self.home.path().join("config"), &mut |p, bytes| {
            out.insert(p.display().to_string(), bytes);
        });
        out
    }
}

fn each_file(dir: &Path, f: &mut dyn FnMut(&Path, Vec<u8>)) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        match e.file_type().unwrap() {
            t if t.is_dir() => each_file(&e.path(), f),
            t if t.is_file() => f(&e.path(), std::fs::read(e.path()).unwrap_or_default()),
            _ => {}
        }
    }
}

/// The rows `("/path", "A B", "what")` of the refused table in the source.
fn rows(source: &str) -> Vec<(String, String, String)> {
    let rows = source.lines().filter(|l| l.starts_with("    (\"/"));
    rows.map(|l| l.split('"').skip(1).step_by(2).map(str::to_string).collect::<Vec<_>>()).map(|w| (w[0].clone(), w[1].clone(), w.get(2).cloned().unwrap_or_default())).collect()
}

fn address(path: &str) -> String {
    let parts = path.split('/').map(|p| if p.starts_with('{') { "x_00000000" } else { p });
    format!("/api{}", parts.collect::<Vec<_>>().join("/"))
}

fn mode_of(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn a_phone_reaches_what_it_may_and_the_key_is_nowhere_else() {
    let d = start_with_remote().await;
    let owner = format!("Bearer {}", d.token);
    assert_eq!(d.send(Method::POST, "/api/remote/key", &[("authorization", &owner)], json!({})).await.1["error"]["code"], "not_the_window");
    let first = d.issue().await;
    let key = d.issue().await;
    assert_eq!(d.phone(&first, Method::GET, "/api/state", Value::Null).await, (401, "gateway_key_refused".into()), "a second key ends the first");
    assert_eq!((mode_of(&d.config("gateway")), mode_of(&d.config("gateway/gateway-key.secret")), mode_of(&d.config("gateway-key.json"))), (0o700, 0o600, 0o600));

    // In, as its device; and the doors that are not for it.
    assert_eq!(d.phone(&key, Method::GET, "/api/state", Value::Null).await.0, 200);
    let bearer = format!("Bearer {key}");
    for (device, code) in [(OLD, "device_revoked"), ("d_ffffffff", "unknown_device")] {
        assert_eq!(d.send(Method::GET, "/api/state", &[("authorization", &bearer), ("x-kagent-device", device)], Value::Null).await.1["error"]["code"], code);
    }
    for path in ["/api/agent/status", "/api/capture", "/api/ticket/redeem"] {
        for method in [Method::GET, Method::POST] {
            let status = d.phone(&key, method.clone(), path, json!({"ticket": "x"})).await.0;
            assert!(status == 401 || status == 405, "{method} {path}: {status}");
        }
    }
    assert_eq!(d.phone(&key, Method::POST, "/api/agent/call", json!({})).await.0, 401);
    assert_eq!(d.phone(&key, Method::GET, "/api/calendar/oauth/callback?state=x&code=y", Value::Null).await, (403, "machine_only".into()));
    assert_eq!(d.send(Method::POST, "/api/gateway/control", &[("authorization", &owner)], json!({})).await.0, 401);

    // Settings: `remote` for nobody here; the owner's token with a device header is the window.
    assert_eq!(d.phone(&key, Method::PUT, "/api/settings", json!({"remote": {"mode": "off"}})).await, (403, "machine_only".into()));
    assert_eq!(d.window(Method::PUT, "/api/settings", json!({"remote": {"mode": "public"}})).await.0, 400);
    let (status, made) = d.send(Method::POST, "/api/sessions", &[("authorization", &bearer), ("x-kagent-device", PHONE)], json!({})).await;
    assert!((200..300).contains(&status), "an ordinary route reaches its handler: {status} {made}");

    // The end: every request 401, the devices stay listed.
    let devices = std::fs::read(d.config("remote-devices.json")).unwrap();
    assert_eq!(d.window(Method::DELETE, "/api/remote/key", json!({})).await, (200, json!({"stoppedTurns": 0, "stoppedRuns": 0})));
    assert_eq!(d.phone(&key, Method::GET, "/api/state", Value::Null).await.0, 401);
    assert_eq!(d.window(Method::DELETE, "/api/remote/key", json!({})).await.0, 404);
    assert!(!d.config("gateway-key.json").exists() && !d.config("gateway/gateway-key.secret").exists());
    assert_eq!(std::fs::read(d.config("remote-devices.json")).unwrap(), devices);

    // No key, whole or without its prefix, in any file the daemon wrote: the audit log, its log, the stores.
    let audit = std::fs::read_to_string(d.home.path().join("data/audit.jsonl")).unwrap();
    for line in ["keyIssued", "keyRevoked", "device_revoked", "/api/sessions"] {
        assert!(audit.contains(line), "{line} is in the audit log");
    }
    each_file(d.home.path(), &mut |p, bytes| {
        for k in [&first, &key] {
            assert!(!bytes.windows(64).any(|w| w == &k.as_bytes()[3..]), "{} holds a Gateway key", p.display());
        }
    });
}

/// remote.md section 9.2 B: what changes the agent's instructions or its reach. The window does each as before.
#[tokio::test]
async fn what_the_agent_is_told_or_may_reach_needs_a_step_up_from_a_phone_only() {
    let d = start_with_remote().await;
    let key = d.issue().await;
    let folder = d.home.path().join("a-project");
    std::fs::create_dir_all(&folder).unwrap();
    assert_eq!(d.window(Method::POST, "/api/projects", json!({"path": folder, "name": "Mine"})).await.0, 201);
    let skill = json!({"name": "from-the-owner", "description": "What it is for", "body": "Do it so."});
    let changed = json!({"description": "What it is for now", "body": "Do it another way."});
    let steps = [
        (Method::POST, "/api/skills", skill, 201),
        (Method::PUT, "/api/skills/from-the-owner", changed, 200),
        (Method::PUT, "/api/skills/from-the-owner/enabled", json!({"enabled": true}), 200),
        (Method::PATCH, "/api/projects/Mine", json!({"coderProfile": "claude-plan"}), 200),
        (Method::PUT, "/api/settings", json!({"memory": {"embeddingModel": ""}}), 200),
        (Method::PUT, "/api/settings", json!({"desktop": {"projectRoots": [folder]}}), 200),
        (Method::PUT, "/api/settings", json!({"skills": {"disabled": []}}), 200),
    ];
    for (method, path, body, done) in steps {
        assert_eq!(d.phone(&key, method.clone(), path, body.clone()).await, (403, "step_up_required".into()), "{method} {path} {body}");
        let (status, answer) = d.window(method.clone(), path, body.clone()).await;
        assert_eq!(status, done, "the window: {method} {path} {body}: {answer}");
    }
    // What only takes something away, or gives the agent nothing, passes from the phone.
    for (method, path, body) in [
        (Method::PUT, "/api/skills/from-the-owner/enabled", json!({"enabled": false})),
        (Method::PATCH, "/api/projects/Mine", json!({"note": "a note"})),
        (Method::PUT, "/api/settings", json!({"memory": {"recallCount": 4}})),
    ] {
        assert_eq!(d.phone(&key, method.clone(), path, body.clone()).await, (200, String::new()), "{method} {path} {body}");
    }
}

#[tokio::test]
async fn every_refused_row_is_refused_and_changes_nothing() {
    let d = start_with_remote().await;
    let key = d.issue().await;
    let before = d.config_files();
    let mut asked = 0;
    for (path, methods, _) in rows(include_str!("../src/remote/class.rs")) {
        for m in methods.split_whitespace() {
            let asker = ASKERS[asked / 9];
            assert_eq!(d.device(asker, &key, m.parse().unwrap(), &address(&path), json!({})).await, (403, "machine_only".into()), "{m} {path}");
            asked += 1;
        }
    }
    assert!(asked >= 18, "{asked} machine-only rows");
    for line in include_str!("../src/remote/routes.txt").lines().filter(|l| l.starts_with('/')) {
        let row: Vec<&str> = line.split('|').map(str::trim).collect();
        let (path, methods) = (row[0], row[2]);
        for m in methods.split_whitespace() {
            assert_eq!(d.phone(&key, m.parse().unwrap(), &address(path), json!({})).await, (403, "step_up_required".into()), "{m} {path}");
            asked += 1;
        }
    }
    assert!(asked > 60, "{asked} rows");
    assert_eq!(d.phone(&key, Method::PUT, "/api/settings", json!({"hooks": []})).await, (403, "step_up_required".into()));
    let after = d.config_files();
    assert_eq!(before.keys().collect::<Vec<_>>(), after.keys().collect::<Vec<_>>());
    // Of the list of devices the counts of their failures change, and nothing else.
    let without_counts = |bytes: &[u8]| {
        let mut list: Value = serde_json::from_slice(bytes).unwrap();
        for d in list["devices"].as_array_mut().unwrap() {
            d.as_object_mut().unwrap().retain(|k, _| k != "failures" && k != "failedAt");
        }
        list
    };
    for (file, bytes) in &before {
        if file.ends_with("/remote-devices.json") {
            assert_eq!(without_counts(bytes), without_counts(&after[file]));
        } else {
            assert!(after[file] == *bytes, "{file} changed");
        }
    }
}

#[tokio::test]
async fn a_socket_belongs_to_its_device_and_closes_with_the_key() {
    let d = start_with_remote().await;
    let key = d.issue().await;
    let bearer = format!("Bearer {key}");
    let ticket = |device: &'static str, socket: &'static str| {
        let (d, bearer) = (&d, &bearer);
        async move {
            let out = d.send(Method::POST, "/api/socket-ticket", &[("authorization", bearer), ("x-kagent-device", device)], json!({"socket": socket})).await.1;
            out["ticket"].as_str().unwrap().to_string()
        }
    };
    let open = |path: String, device: Option<&'static str>| {
        let mut req = format!("ws://127.0.0.1:{}{path}", d.port).into_client_request().unwrap();
        if let Some(device) = device {
            req.headers_mut().insert("authorization", bearer.parse().unwrap());
            req.headers_mut().insert("x-kagent-device", device.parse().unwrap());
        }
        async move {
            match tokio_tungstenite::connect_async(req).await {
                Ok((ws, _)) => Ok(ws),
                Err(tokio_tungstenite::tungstenite::Error::Http(res)) => Err(res.status().as_u16()),
                Err(e) => panic!("{e}"),
            }
        }
    };
    let events = |t: &str| format!("/ws?ticket={t}");
    assert_eq!(open(events(&ticket(PHONE, "events").await), Some(OTHER)).await.err(), Some(401), "another device's ticket");
    assert_eq!(open(events(&ticket(PHONE, "events").await), None).await.err(), Some(401), "a phone's ticket at the machine");
    let own = d.window(Method::POST, "/api/socket-ticket", json!({"socket": "events"})).await.1["ticket"].as_str().unwrap().to_string();
    assert_eq!(open(events(&own), Some(PHONE)).await.err(), Some(401), "the window's ticket through the Gateway");
    let live = |t: &str| format!("/live?ticket={t}");
    assert_eq!(open(live(&ticket(PHONE, "live").await), Some(OTHER)).await.err(), Some(401), "another device's ticket for voice");
    assert_eq!(open(live(&ticket(PHONE, "live").await), None).await.err(), Some(401), "a phone's ticket for voice at the machine");
    assert!(open(live(&ticket(PHONE, "live").await), Some(PHONE)).await.is_ok(), "voice opens; the broker takes no spoken yes where a Step-up is needed");

    let mut phone = open(events(&ticket(PHONE, "events").await), Some(PHONE)).await.expect("its own ticket opens it");
    let own = d.window(Method::POST, "/api/socket-ticket", json!({"socket": "events"})).await.1["ticket"].as_str().unwrap().to_string();
    let mut window = open(events(&own), None).await.expect("the window's socket");
    assert_eq!(d.window(Method::DELETE, "/api/remote/key", json!({})).await.0, 200);
    let closed = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match phone.next().await {
                Some(Ok(Message::Close(Some(frame)))) => return u16::from(frame.code),
                Some(Ok(_)) => {}
                other => panic!("closed without a code: {other:?}"),
            }
        }
    });
    assert_eq!(closed.await.expect("the phone's socket closes"), 4003);
    let heard = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(Ok(m)) = window.next().await {
            if m.to_text().is_ok_and(|t| t.contains("remoteChanged")) {
                return true;
            }
        }
        false
    });
    assert!(heard.await.expect("the window hears of the change"), "the window's own socket stays open");
}

#[tokio::test]
async fn a_user_who_never_turns_it_on_gets_no_file_and_no_way_in() {
    let d = start(&[]).await;
    let key = format!("gk_{}", "a".repeat(64));
    assert_eq!(d.phone(&key, Method::GET, "/api/state", Value::Null).await.0, 401);
    for name in ["gateway", "gateway-key.json", "remote-devices.json"] {
        assert!(!d.config(name).exists(), "{name}");
    }
    let real = d.issue().await;
    assert_eq!(d.phone(&real, Method::GET, "/api/state", Value::Null).await, (403, "remote_off".into()), "a key alone opens nothing");
}

#[tokio::test]
async fn settings_that_cannot_be_read_let_nobody_in_and_the_daemon_still_answers_the_owner() {
    let device = json!({"id": PHONE, "name": "Pixel", "tlsKey": "t", "stepUpKey": "s", "pairedAt": "2026-12-27T10:00:00Z", "lastSeen": "2026-12-27T10:00:00Z"});
    let devices = json!({"schemaVersion": 1, "machine": "desk", "devices": [device], "revoked": []});
    let odd = json!({"remote": {"mode": "lan", "address": "192.168.1.5", "alowedDevices": []}});
    let d = start(&[("settings.json", odd), ("remote-devices.json", devices)]).await;
    let key = d.issue().await;
    assert_eq!(d.phone(&key, Method::GET, "/api/state", Value::Null).await, (403, "remote_off".into()));
    assert_eq!(d.window(Method::GET, "/api/state", Value::Null).await.0, 200);
}

/// Without a built page the daemon has no fallback of its own, and axum takes the one of the router that was merged last: with a layer
/// around it that is the door of that router. It is the door of the agent routes, as it was before there was a Gateway.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_page_an_unknown_path_never_gets_the_answer_of_the_gateways_door() {
    // The page is looked for beside the program and in the working folder: a link to it in a folder of its own has neither.
    let place = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let program = place.path().join("a/b/kagentd");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::hard_link(env!("CARGO_BIN_EXE_kagentd"), &program).unwrap();
    let d = start_program_with_remote(&program).await;
    let (window, gateway) = (format!("Bearer {}", d.token), format!("Bearer {}", d.issue().await));
    let none: &[(&str, &str)] = &[];
    let owner = [("authorization", window.as_str()), ("origin", d.base.as_str())];
    let phone = [("authorization", gateway.as_str()), ("x-kagent-device", PHONE)];
    for (who, headers) in [("nobody", none), ("the window", &owner[..]), ("a phone", &phone[..])] {
        // The same door under its own path says what the answer is.
        let agents = d.send(Method::GET, "/api/agent/status", headers, json!({})).await;
        assert!(agents.0 == 401 || agents.0 == 403, "{who}: {agents:?}");
        for path in ["/", "/nope"] {
            let answer = d.send(Method::GET, path, headers, json!({})).await;
            assert_eq!(answer, agents, "{who} at {path}");
            assert_ne!(answer.1["error"]["code"], "gateway_key_refused", "{who} at {path}");
        }
    }
    let code = |(status, body): (u16, Value)| (status, body["error"]["code"].as_str().unwrap_or("").to_string());
    for (headers, status, said) in [(none, 401, "unauthorized"), (&owner[..], 404, "not_found"), (&phone[..], 404, "not_found")] {
        assert_eq!(code(d.send(Method::GET, "/api/nope", headers, json!({})).await), (status, said.to_string()));
    }
    // Under its own path the door still answers, also where there is no route.
    assert_eq!(code(d.send(Method::GET, "/api/gateway/nope", &owner, json!({})).await), (401, "gateway_key_refused".into()));
    assert_eq!(code(d.send(Method::GET, "/api/gateway/nope", &phone, json!({})).await), (404, "not_found".into()));
}
