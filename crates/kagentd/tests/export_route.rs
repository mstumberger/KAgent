//! `POST /api/runs/:id/export` through the REAL daemon (workflows.md section 33): the debug binary of this build under a temporary
//! `KAGENT_HOME` and `HOME` on a spare port. The daemon's redactor and the check of the key that signs the pins are wired. The owner's
//! folders and daemon are never touched.

use std::io::Read;
use std::net::TcpListener;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{json, Value};

mod common;

const RUN: &str = "run_exprt001";

struct Daemon {
    child: Child,
    home: PathBuf,
}

impl Drop for Daemon {
    /// The process group of its own, by its id; never a process by its name.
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

/// A finished run with pins and one long message, as a restart finds it.
fn record() -> Value {
    let definition = kagent_core::workflow::shipped::all(&|_, _| true).into_iter().find(|d| d.name == "plan-only").expect("shipped");
    let now = chrono::Utc::now();
    json!({"id": RUN, "workflow": "plan-only", "definition": definition, "project": "/nonexistent", "goal": "g", "title": "g", "state": "done", "runSession": "s",
        "messages": [{"id": "m_1", "task": "", "text": "see the file", "state": "delivered", "at": now, "file": "messages/m_1.txt"}],
        "pins": {"version": 1, "engine": "9", "definitionHash": "b", "checksHash": "c", "profiles": [], "models": [], "mac": "d"},
        "createdAt": now, "updatedAt": now})
}

#[tokio::test]
async fn the_owners_export_redacts_what_the_daemon_knows_and_needs_its_key() {
    let home = std::env::temp_dir().join(format!("kagent-export-route-{}", std::process::id()));
    let user = home.join("user");
    let run = home.join("data/runs").join(RUN);
    std::fs::create_dir_all(run.join("messages")).unwrap();
    std::fs::create_dir_all(&user).unwrap();
    std::fs::write(run.join("run.json"), record().to_string()).unwrap();
    let port = spare_port();
    let child = Command::new(env!("CARGO_BIN_EXE_kagentd"))
        .arg("serve")
        .env("KAGENT_HOME", &home)
        .env("HOME", &user)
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
    let _daemon = Daemon { child, home: home.clone() };
    let http = reqwest::Client::builder().timeout(Duration::from_secs(30)).build().unwrap();
    let token = common::ready_token(&http, port, &home.join("config/token"), Duration::from_secs(60)).await.expect("the daemon answered within a minute");
    let key = std::fs::read_to_string(home.join("config/runs.secret")).expect("made at the start").trim().to_string();
    std::fs::write(run.join("messages/m_1.txt"), format!("the token {token} and the key {key} end")).unwrap();

    let post = || http.post(format!("http://127.0.0.1:{port}/api/runs/{RUN}/export")).bearer_auth(&token).send();
    let res = post().await.unwrap();
    let status = res.status().as_u16();
    let out: Value = res.json().await.unwrap();
    assert_eq!(status, 200, "{out}");
    let path = PathBuf::from(out["path"].as_str().unwrap());
    assert!(path.starts_with(user.join("Documents/KAgent/runs")), "{}", path.display());
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(&path).unwrap()).read_to_end(&mut raw).unwrap();
    let raw = String::from_utf8_lossy(&raw);
    assert!(raw.contains("manifest.json") && raw.contains("the token "), "the message is in it");
    assert!(!raw.contains(&token) && !raw.contains(&key));
    assert!(raw.contains("<redacted"), "the daemon's own redactor ran");

    // A run with pins and no key that can be read: nothing is exported.
    std::fs::remove_file(home.join("config/runs.secret")).unwrap();
    let res = post().await.unwrap();
    assert_eq!(res.status().as_u16(), 500);
    assert!(res.text().await.unwrap().contains("the key of the runs"));
}
