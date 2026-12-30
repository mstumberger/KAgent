//! A restored folder under the REAL daemon (docs/specs/backup.md section 7): what the owner made in one KAgent is there in the copy. Two temporary
//! homes, spare ports, no keyring.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use kagent_core::testkit::spare_port;
use serde_json::{json, Value};

mod common;

struct Daemon {
    child: Child,
    port: u16,
    token: String,
    http: reqwest::Client,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", self.child.id())]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn program(home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_kagentd"));
    c.env("KAGENT_HOME", home).env("HOME", home.join("user")).env("KAGENT_NO_TRAY", "1").env("KAGENT_NO_NOTIFY", "1").env("KAGENT_PRIV", "/nonexistent/kagent-priv");
    c.env("KAGENT_FAKE_CODER_BIN", "/nonexistent/kagent-coder").env("KAGENT_FAKE_OLLAMA", format!("http://127.0.0.1:{}", spare_port())).env_remove("KAGENT_KEYRING");
    c.stdin(Stdio::null());
    c
}

impl Daemon {
    async fn start(home: &Path) -> Self {
        std::fs::create_dir_all(home.join("user")).unwrap();
        let port = spare_port();
        let child = program(home).arg("serve").env("KAGENT_PORT", port.to_string()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn().unwrap();
        let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).build().unwrap();
        let mut it = Self { child, port, token: String::new(), http };
        it.token = common::ready_token(&it.http, port, &home.join("config/token"), Duration::from_secs(60)).await.expect("the daemon answered within a minute");
        it
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Value {
        let mut r = self.http.request(method, format!("http://127.0.0.1:{}/api{path}", self.port)).bearer_auth(&self.token);
        if let Some(b) = body {
            r = r.json(&b);
        }
        let res = r.send().await.unwrap();
        let (status, text) = (res.status(), res.text().await.unwrap());
        assert!(status.is_success(), "{path}: {status} {text}");
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }
}

fn backup(home: &Path, args: &[&str]) -> String {
    let out = program(home).arg("backup").args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[tokio::test]
async fn a_daemon_on_the_restored_folder_shows_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("first"), dir.path().join("second"));
    let a = Daemon::start(&first).await;
    let post = reqwest::Method::POST;
    a.call(post.clone(), "/sessions", Some(json!({}))).await;
    a.call(post.clone(), "/memory", Some(json!({"name": "tea", "type": "user", "description": "What the owner drinks", "content": "Green tea in the morning."}))).await;
    a.call(post.clone(), "/tickets", Some(json!({"title": "Water the plants"}))).await;
    // While the first daemon runs.
    backup(&first, &[]);
    let file = std::fs::read_dir(first.join("backups")).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "gz")).unwrap();
    let said = backup(&first, &["restore", file.to_str().unwrap(), "--into", second.to_str().unwrap()]);
    assert!(said.contains("Do not let two KAgents work at once"), "{said}");
    assert!(!second.join("config/token").exists(), "the copy makes a token of its own");

    let b = Daemon::start(&second).await;
    assert_ne!(a.token, b.token);
    let get = reqwest::Method::GET;
    for (path, pick) in [("/sessions", "id"), ("/memory", "name"), ("/tickets", "title")] {
        let (one, two) = (a.call(get.clone(), path, None).await, b.call(get.clone(), path, None).await);
        let (one, two) = (all(&one, pick), all(&two, pick));
        assert!(!one.is_empty(), "{path}");
        assert_eq!(one, two, "{path}");
    }
    assert!(backup(&second, &["list"]).contains("no backups"));
    let checked = program(&second).args(["audit", "verify"]).output().unwrap();
    assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
}

/// Every text under the key `key`, sorted.
fn all(v: &Value, key: &str) -> Vec<String> {
    fn walk(v: &Value, key: &str, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => m.iter().for_each(|(k, v)| match v.as_str() {
                Some(s) if k == key => out.push(s.into()),
                _ => walk(v, key, out),
            }),
            Value::Array(a) => a.iter().for_each(|v| walk(v, key, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(v, key, &mut out);
    out.sort();
    out
}
