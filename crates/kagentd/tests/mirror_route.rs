//! The doors of the owner's Jira mirror of a ticket through the REAL daemon (tickets.md sections 16.3 and 16.9): the debug binary of this
//! build under a temporary `KAGENT_HOME` on a spare port, with the REST backend pointed at a fake Jira (Cloud, written from the documentation,
//! not recorded) that records every request. Each door that must not write (the setting off, no `Origin`, another `Origin`, an agent token,
//! a capture key, no token, a body with an unknown field) is refused by the daemon's own router and the fake Jira saw no request at all; the
//! owner's click (his token and the page's `Origin`) makes one issue, and a second click makes none. The owner's daemon on 7878 is never
//! touched.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

struct Daemon {
    child: Child,
    home: PathBuf,
    port: u16,
}

impl Drop for Daemon {
    /// The daemon runs in a process group of its own (`process_group(0)`): the group is stopped by its id, the daemon and every child it
    /// started with it. Never a process by its name.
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

/// The fake Jira: what it was asked (`METHOD path`), and the issues it holds as `(key, label)`.
#[derive(Default)]
struct Jira {
    requests: Vec<String>,
    issues: Vec<(String, String)>,
}

fn answer(j: &mut Jira, method: &str, path: &str, body: &str) -> (u16, Value) {
    let p = path.split('?').next().unwrap_or("");
    let parts: Vec<&str> = p.trim_start_matches("/rest/api/3/").split('/').collect();
    match (method, parts.as_slice()) {
        ("GET", ["myself"]) => (200, json!({"accountId": "acc-me", "displayName": "Me Tester", "emailAddress": "me@example.test"})),
        ("GET", ["search", "jql"]) | ("GET", ["search"]) => {
            let found: Vec<Value> = j.issues.iter().filter(|(_, label)| path.contains(label.as_str())).map(|(k, _)| json!({"key": k, "fields": {"summary": "x", "status": {"name": "To Do"}}})).collect();
            (200, json!({"issues": found, "isLast": true}))
        }
        ("POST", ["issue"]) => {
            let sent: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let key = format!("KA-{}", 301 + j.issues.len());
            j.issues.push((key.clone(), sent["fields"]["labels"][0].as_str().unwrap_or("").to_string()));
            (201, json!({"id": "10050", "key": key, "self": "http://elsewhere.example/x"}))
        }
        _ => (404, json!({"errorMessages": ["Issue does not exist"]})),
    }
}

fn serve_jira(listener: TcpListener, jira: Arc<Mutex<Jira>>) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let mut length = 0usize;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let mut words = line.split_whitespace();
            let (method, path) = (words.next().unwrap_or("").to_string(), words.next().unwrap_or("").to_string());
            let (status, out) = {
                let mut j = jira.lock().unwrap();
                j.requests.push(format!("{method} {path}"));
                answer(&mut j, &method, &path, &String::from_utf8_lossy(&body))
            };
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
    async fn send(&self, method: reqwest::Method, path: &str, bearer: Option<&str>, origin: Option<&str>, body: Value) -> (u16, Value) {
        let mut r = self.http.request(method, format!("{}{path}", self.base)).json(&body);
        if let Some(b) = bearer {
            r = r.bearer_auth(b);
        }
        if let Some(o) = origin {
            r = r.header("origin", o);
        }
        let resp = r.send().await.unwrap();
        let status = resp.status().as_u16();
        (status, resp.json().await.unwrap_or(Value::Null))
    }

    async fn owner(&self, method: reqwest::Method, path: &str, body: Value) -> Value {
        let (status, out) = self.send(method, path, Some(&self.token), None, body).await;
        assert!((200..300).contains(&status), "{path}: {status} {out}");
        out
    }
}

#[tokio::test]
async fn only_the_owners_click_through_the_real_router_mirrors_a_ticket_once_and_every_other_door_reaches_no_jira() {
    let home = std::env::temp_dir().join(format!("kagent-mirror-route-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let jira = Arc::new(Mutex::new(Jira::default()));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let jira_base = format!("http://{}", listener.local_addr().unwrap());
    serve_jira(listener, jira.clone());
    let d = start(&home);
    let token_file = home.join("config/token");
    let started = Instant::now();
    let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap();
    let mut api = None;
    while started.elapsed() < Duration::from_secs(60) {
        if let Ok(token) = std::fs::read_to_string(&token_file) {
            let a = Api { base: format!("http://127.0.0.1:{}", d.port), token: token.trim().to_string(), http: http.clone() };
            if a.send(reqwest::Method::GET, "/api/state", Some(&a.token), None, Value::Null).await.0 == 200 {
                api = Some(a);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let api = api.expect("the daemon answered within a minute");
    let page = format!("http://127.0.0.1:{}", d.port);

    // The owner sets the backend up and the mirror's project; the mirror still off.
    let jira_cfg = json!({"backend": "rest", "kind": "cloud", "address": jira_base, "email": "me@example.test", "allowLocal": true});
    api.owner(reqwest::Method::PUT, "/api/settings", json!({"tracker": {"jira": jira_cfg}, "tickets": {"jiraMirror": {"project": "KA"}}})).await;
    api.owner(reqwest::Method::PUT, "/api/time/jira/credential", json!({"token": "test-token-not-real"})).await;
    let ticket = api.owner(reqwest::Method::POST, "/api/tickets", json!({"title": "Fix the overlay focus", "description": "It loses focus."})).await;
    let key = ticket["key"].as_str().unwrap().to_string();
    let view = api.owner(reqwest::Method::GET, &format!("/api/tickets/{key}/jira"), Value::Null).await;
    assert_eq!((view["enabled"].as_bool(), view["canWrite"].as_bool()), (Some(false), Some(true)), "{view}");
    let ask = json!({"digest": view["preview"]["digest"], "site": view["site"]});
    let path = format!("/api/tickets/{key}/jira/create");
    let seen = || jira.lock().unwrap().requests.clone();
    let before = seen();

    // The setting off: refused, even with the owner's token and the page's Origin.
    let (status, out) = api.send(reqwest::Method::POST, &path, Some(&api.token), Some(&page), ask.clone()).await;
    assert_eq!((status, out["error"]["code"].as_str()), (403, Some("mirror_off")), "{out}");
    let (status, _) = api.send(reqwest::Method::GET, &format!("/api/tickets/{key}/jira/remote"), Some(&api.token), None, Value::Null).await;
    assert_eq!(status, 403, "a read of Jira is refused while off too");
    api.owner(reqwest::Method::PUT, "/api/settings", json!({"tickets": {"jiraMirror": {"enabled": true}}})).await;

    // Every other door, with the setting on.
    let agent = api.owner(reqwest::Method::POST, "/api/agent-tokens", json!({"name": "walker"})).await;
    let agent_token = agent["token"].as_str().expect("the agent token, shown once").to_string();
    let mut extra = ask.clone();
    extra["key"] = json!("KA-1");
    for (who, bearer, origin, body, want) in [
        ("no Origin (a script with the owner's token)", Some(api.token.as_str()), None, ask.clone(), 403),
        ("another page", Some(api.token.as_str()), Some("https://evil.example"), ask.clone(), 403),
        ("KAgent's port, another host", Some(api.token.as_str()), Some("http://127.0.0.2:1"), ask.clone(), 403),
        ("an agent token", Some(agent_token.as_str()), Some(page.as_str()), ask.clone(), 403),
        ("a capture key", Some("ck_0123456789abcdef0123456789abcdef"), Some(page.as_str()), ask.clone(), 401),
        ("no token", None, Some(page.as_str()), ask.clone(), 401),
        ("a body with an unknown field", Some(api.token.as_str()), Some(page.as_str()), extra, 400),
    ] {
        let (status, out) = api.send(reqwest::Method::POST, &path, bearer, origin, body).await;
        assert_eq!(status, want, "{who}: {out}");
    }
    for agent_path in [format!("/api/agent/tickets/{key}/jira/create"), format!("/api/agent/tickets/{key}/jira")] {
        let (status, _) = api.send(reqwest::Method::POST, &agent_path, Some(&agent_token), Some(&page), ask.clone()).await;
        assert!(status == 404 || status == 403 || status == 405, "no such route on the agent API: {agent_path} {status}");
    }
    let (status, _) = api.send(reqwest::Method::PUT, &format!("/api/tickets/{key}"), Some(&api.token), Some(&page), json!({"jira": {"state": "mirrored", "key": "KA-9"}})).await;
    assert_eq!(status, 400, "the record is never taken from a body");
    assert_eq!(seen(), before, "not one request reached Jira through a refused door");

    // The ticket changes after the owner looked (a model's `tickets update`, another window): the old digest is refused, Jira hears nothing.
    api.owner(reqwest::Method::PUT, &format!("/api/tickets/{key}"), json!({"description": "It loses focus. Other words."})).await;
    let (status, out) = api.send(reqwest::Method::POST, &path, Some(&api.token), Some(&page), ask.clone()).await;
    assert_eq!((status, out["error"]["code"].as_str()), (409, Some("changed")), "{out}");
    assert_eq!(seen(), before, "a stale confirmation reached Jira");
    let view = api.owner(reqwest::Method::GET, &format!("/api/tickets/{key}/jira"), Value::Null).await;
    let ask = json!({"digest": view["preview"]["digest"], "site": view["site"]});

    // The owner's click: one issue; a second click: none.
    let (status, out) = api.send(reqwest::Method::POST, &path, Some(&api.token), Some(&page), ask.clone()).await;
    assert_eq!(status, 200, "{out}");
    assert_eq!(out["jira"]["key"], "KA-301", "{out}");
    assert_eq!(out["jira"]["url"], format!("{jira_base}/browse/KA-301"), "{out}");
    let (status, out) = api.send(reqwest::Method::POST, &path, Some(&api.token), Some(&page), ask.clone()).await;
    assert_eq!((status, out["error"]["code"].as_str()), (409, Some("already_mirrored")), "{out}");
    let creates = seen().iter().filter(|r| r.starts_with("POST ") && r.ends_with("/issue")).count();
    assert_eq!(creates, 1, "{:?}", seen());
    drop(d);
}
