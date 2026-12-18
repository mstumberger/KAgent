//! The doors of the owner's log route through the REAL daemon (time-tracker.md sections 13.3 and 13.10, the security review of K5): the
//! debug binary of this build under a temporary `KAGENT_HOME` on a spare port, with the REST backend pointed at a fake Jira (Cloud, written
//! from the documentation, not recorded) that records every request. Each door that must not write (no `Origin`, another `Origin`, an agent
//! token, a capture key, the setting off) is refused by the daemon's own router, and the fake Jira saw no request at all; the owner's click
//! (his token and the page's `Origin`) makes one worklog. The owner's daemon on 7878 is never touched; the tracker itself stays off.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const DAY: &str = "2026-11-27";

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

/// The fake Jira: what it was asked (`METHOD path`), and the worklogs it holds as Jira's JSON.
#[derive(Default)]
struct Jira {
    requests: Vec<String>,
    worklogs: Vec<Value>,
}

fn answer(j: &mut Jira, method: &str, path: &str, body: &str) -> (u16, Value) {
    let p = path.split('?').next().unwrap_or("");
    let parts: Vec<&str> = p.trim_start_matches("/rest/api/3/").split('/').collect();
    match (method, parts.as_slice()) {
        ("GET", ["myself"]) => (200, json!({"accountId": "acc-me", "displayName": "Me Tester", "emailAddress": "me@example.test"})),
        ("GET", ["search", "jql"]) | ("GET", ["search"]) => (200, json!({"issues": [{"key": "KA-1", "fields": {"summary": "First", "status": {"name": "In Progress"}}}], "isLast": true})),
        ("GET", ["issue", "KA-1"]) => (200, json!({"key": "KA-1", "fields": {"summary": "First", "status": {"name": "In Progress"}}})),
        ("GET", ["issue", "KA-1", "worklog"]) => (200, json!({"startAt": 0, "maxResults": 5000, "total": j.worklogs.len(), "worklogs": j.worklogs})),
        ("POST", ["issue", "KA-1", "worklog"]) => {
            let sent: Value = serde_json::from_str(body).unwrap_or(Value::Null);
            let w = json!({"id": format!("{}", 10001 + j.worklogs.len()), "author": {"accountId": "acc-me"}, "started": sent["started"], "timeSpentSeconds": sent["timeSpentSeconds"], "comment": sent["comment"]});
            j.worklogs.push(w.clone());
            (201, w)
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
async fn only_the_owners_click_through_the_real_router_writes_and_every_other_door_reaches_no_jira() {
    let home = std::env::temp_dir().join(format!("kagent-log-route-{}", std::process::id()));
    let folder = home.join("worklog");
    std::fs::create_dir_all(folder.join("November")).unwrap();
    std::fs::write(
        folder.join("November").join(format!("{DAY}.json")),
        json!({"date": DAY, "rows": [{"start": "09:00", "end": "09:45", "issue": "KA-1", "comment": "wired it", "estimated": false, "evidence": "git"}]}).to_string(),
    )
    .unwrap();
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

    // The owner sets the backend up, logging still off.
    let jira_cfg = json!({"backend": "rest", "kind": "cloud", "address": jira_base, "email": "me@example.test", "allowLocal": true, "logging": false});
    api.owner(reqwest::Method::PUT, "/api/settings", json!({"tracker": {"worklog": {"folder": folder.display().to_string()}, "jira": jira_cfg}})).await;
    api.owner(reqwest::Method::PUT, "/api/time/jira/credential", json!({"token": "test-token-not-real"})).await;
    let day = api.owner(reqwest::Method::GET, &format!("/api/time/day?date={DAY}"), Value::Null).await;
    let view = api.owner(reqwest::Method::GET, "/api/time/jira", Value::Null).await;
    let ask = json!({"action": "log", "version": day["version"], "site": view["site"], "overCap": false, "seenTotalSeconds": 2700,
                     "rows": [{"index": 0, "issue": "KA-1", "start": "09:00", "end": "09:45", "comment": "wired it"}]});
    let path = format!("/api/time/day/{DAY}/log");
    let seen = || jira.lock().unwrap().requests.clone();
    let before = seen();

    // The setting off: refused, even with the owner's token and the page's Origin.
    let (status, out) = api.send(reqwest::Method::POST, &path, Some(&api.token), Some(&page), ask.clone()).await;
    assert_eq!((status, out["error"]["code"].as_str()), (403, Some("logging_off")), "{out}");
    api.owner(reqwest::Method::PUT, "/api/settings", json!({"tracker": {"jira": {"logging": true}}})).await;

    // Every other door, with the setting on.
    let agent = api.owner(reqwest::Method::POST, "/api/agent-tokens", json!({"name": "walker"})).await;
    let agent_token = agent["token"].as_str().expect("the agent token, shown once").to_string();
    for (who, bearer, origin, want) in [
        ("no Origin (a script with the owner's token)", Some(api.token.as_str()), None, 403),
        ("another page", Some(api.token.as_str()), Some("https://evil.example"), 403),
        ("KAgent's port, another host", Some(api.token.as_str()), Some("http://127.0.0.2:1"), 403),
        ("an agent token", Some(agent_token.as_str()), Some(page.as_str()), 403),
        ("a capture key", Some("ck_0123456789abcdef0123456789abcdef"), Some(page.as_str()), 401),
        ("no token", None, Some(page.as_str()), 401),
    ] {
        let (status, out) = api.send(reqwest::Method::POST, &path, bearer, origin, ask.clone()).await;
        assert_eq!(status, want, "{who}: {out}");
    }
    let (status, _) = api.send(reqwest::Method::POST, &format!("/api/agent/time/day/{DAY}/log"), Some(&agent_token), Some(&page), ask.clone()).await;
    assert!(status == 404 || status == 403, "no such route on the agent API: {status}");
    assert_eq!(seen(), before, "not one request reached Jira through a refused door");

    // The review's confirmation flag (section 13.7.1): from KAgent's page only, with an id; it writes nothing.
    let flag = |id: &str, open: bool| json!({"id": id, "open": open});
    assert_eq!(api.send(reqwest::Method::POST, "/api/time/review/confirm", Some(&api.token), None, flag("page-a", false)).await.0, 403, "no Origin");
    assert_eq!(api.send(reqwest::Method::POST, "/api/time/review/confirm", Some(&api.token), Some("https://evil.example"), flag("page-a", false)).await.0, 403);
    assert_eq!(api.send(reqwest::Method::POST, "/api/time/review/confirm", Some(&api.token), Some(&page), flag("a b", true)).await.0, 400, "a bad id");
    let (status, out) = api.send(reqwest::Method::POST, "/api/time/review/confirm", Some(&api.token), Some(&page), flag("page-a", true)).await;
    assert_eq!((status, out["open"].as_bool()), (200, Some(true)), "{out}");
    assert_eq!(api.send(reqwest::Method::POST, "/api/time/review/confirm", Some(&api.token), Some(&page), flag("page-a", false)).await.0, 200);

    // The owner's click: one worklog.
    let (status, out) = api.send(reqwest::Method::POST, &path, Some(&api.token), Some(&page), ask.clone()).await;
    assert_eq!(status, 200, "{out}");
    assert_eq!(out["results"][0]["state"], "logged", "{out}");
    let posts = seen().iter().filter(|r| r.starts_with("POST ") && r.contains("/worklog")).count();
    assert_eq!(posts, 1, "{:?}", seen());
    assert_eq!(jira.lock().unwrap().worklogs.len(), 1);
    drop(d);
}
