//! docs/specs/self-test.md, case F, through the REAL daemon: the debug binary of this build under a temporary `KAGENT_HOME` and `HOME`
//! on a spare port. A foreign `Host` (a page that rebound its name to this machine) is answered 421 on every door, and a JSON route
//! refuses a body over the limit. Case G9: a daemon whose guards are misspelt starts, and says so to every page that connects. That no route takes a token from the address is `no_token_address.rs` and `socket_ticket_tests.rs`.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use kagent_core::testkit::spare_port;
use reqwest::Method;
use serde_json::{json, Value};

mod common;

struct Daemon(Child);

impl Drop for Daemon {
    /// The daemon runs in a process group of its own: the group is stopped by its id. Never a process by its name.
    fn drop(&mut self) {
        let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", self.0.id())]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(home: &Path, port: u16) -> Daemon {
    let child = Command::new(env!("CARGO_BIN_EXE_kagentd"))
        .arg("serve")
        .env("KAGENT_HOME", home.join("kagent"))
        .env("HOME", home)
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
    Daemon(child)
}

#[tokio::test]
async fn a_foreign_host_is_turned_away_and_a_body_over_the_limit_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let port = spare_port();
    let _daemon = start(home.path(), port);
    let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap();
    let token = common::ready_token(&http, port, &home.path().join("kagent/config/token"), Duration::from_secs(60)).await.expect("the daemon answered within a minute");
    let base = format!("http://127.0.0.1:{port}");
    let send = |method: Method, path: &str, host: String, body: Option<String>| {
        let mut r = http.request(method, format!("{base}{path}")).bearer_auth(&token).header("host", host);
        if let Some(b) = body {
            r = r.header("content-type", "application/json").body(b);
        }
        r.send()
    };

    // The right token does not help a foreign name.
    for host in ["evil.example".to_string(), format!("evil.example:{port}"), format!("127.0.0.1.evil.example:{port}"), "127.0.0.1:1".to_string(), format!("[::1]:{port}")] {
        for path in ["/api/state", "/api/settings", "/ws", "/live", "/", "/index.html"] {
            let status = send(Method::GET, path, host.clone(), None).await.unwrap().status().as_u16();
            assert_eq!(status, 421, "{host} {path}");
        }
        let status = send(Method::PUT, "/api/settings", host.clone(), Some(json!({"permissionMode": "full"}).to_string())).await.unwrap().status().as_u16();
        assert_eq!(status, 421, "{host}: a change");
    }
    for host in [format!("127.0.0.1:{port}"), format!("localhost:{port}")] {
        assert_eq!(send(Method::GET, "/api/state", host, None).await.unwrap().status().as_u16(), 200);
    }

    // 2 MiB is the limit of a JSON route.
    let own = format!("127.0.0.1:{port}");
    // One byte over: the daemon has to read the whole body to see it, so its answer is never lost to a connection closed mid-send.
    let frame = json!({"persona": {"name": ""}, "permissionMode": "full"}).to_string();
    let big = json!({"persona": {"name": "x".repeat(2 * 1024 * 1024 + 1 - frame.len())}, "permissionMode": "full"}).to_string();
    assert_eq!(big.len(), 2 * 1024 * 1024 + 1);
    for (method, path) in [(Method::PUT, "/api/settings"), (Method::POST, "/api/sessions")] {
        let status = send(method, path, own.clone(), Some(big.clone())).await.unwrap().status().as_u16();
        assert_eq!(status, 413, "{path}");
    }
    let state: Value = send(Method::GET, "/api/state", own, None).await.unwrap().json().await.unwrap();
    assert_eq!(state["settings"]["permissionMode"], "ask", "nothing of the refused requests took effect");
}

/// Case G9 (config.md section 2.1): the notices come right after `hello`, to every page that connects, not once at the start.
#[tokio::test]
async fn a_daemon_with_misspelt_guards_starts_and_tells_every_page() {
    use futures::StreamExt;
    let home = tempfile::tempdir().unwrap();
    let port = spare_port();
    let config = home.path().join("kagent/config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("settings.json"), json!({"permisionMode": "full", "toolOverrides": {"shel": "deny"}, "hooks": {"evnts": {}}}).to_string()).unwrap();
    std::fs::write(config.join("allow-list.json"), json!({"version": 1, "entries": [{"id": "al_1", "program": "/usr/bin/hostname", "argz": []}]}).to_string()).unwrap();
    let _daemon = start(home.path(), port);
    let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap();
    let token = common::ready_token(&http, port, &config.join("token"), Duration::from_secs(60)).await.expect("the daemon starts");
    let base = format!("http://127.0.0.1:{port}");
    let state: Value = http.get(format!("{base}/api/state")).bearer_auth(&token).send().await.unwrap().json().await.unwrap();
    assert_eq!(state["settings"]["permissionMode"], "read-only");
    for page in ["the first page", "a page that connects later"] {
        let made: Value = http.post(format!("{base}/api/socket-ticket")).bearer_auth(&token).json(&json!({"socket": "events"})).send().await.unwrap().json().await.unwrap();
        let ticket = made["ticket"].as_str().unwrap_or_else(|| panic!("{made}"));
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/ws?ticket={ticket}")).await.unwrap();
        let mut told = Vec::new();
        while told.len() < 4 {
            let frame = tokio::time::timeout(Duration::from_secs(20), socket.next()).await.unwrap_or_else(|_| panic!("{page}: {told:?}")).unwrap().unwrap();
            let Ok(event) = serde_json::from_str::<Value>(frame.to_text().unwrap_or("")) else { continue };
            if event["key"].as_str().is_some_and(|k| k.starts_with("guard:")) {
                assert_eq!(event["level"], "warn");
                told.push(event["text"].as_str().unwrap().to_string());
            }
        }
        for words in ["did you mean \"permissionMode\"?", "did you mean \"shell\"?", "every tool call asks", "allow-list.json: the entry al_1 is not loaded"] {
            assert!(told.iter().any(|t| t.contains(words)), "{page}: {words}: {told:#?}");
        }
    }
}
