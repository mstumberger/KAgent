//! The doors of the clusters through the REAL daemon (kubernetes.md sections 1 and 3): the debug binary of this build under a temporary
//! `KAGENT_HOME` on a spare port. Only the owner's token changes `settings.kube`, a bad section is refused, and an outside agent cannot call
//! the `kube` tool while it is on. The settings name a kubectl that does not exist, so no kubectl can start. The owner's daemon on 7878 is
//! never touched.

use std::net::TcpListener;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use reqwest::Method;
use serde_json::{json, Value};

mod common;

struct Daemon {
    child: Child,
    home: PathBuf,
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

fn start(home: &Path, port: u16) -> Daemon {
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
    Daemon { child, home: home.to_path_buf() }
}

#[tokio::test]
async fn only_the_owner_lists_a_cluster_and_an_outside_agent_reads_none() {
    let home = std::env::temp_dir().join(format!("kagent-kube-route-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let port = spare_port();
    let _daemon = start(&home, port);
    let http = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().unwrap();
    let token = common::ready_token(&http, port, &home.join("config/token"), Duration::from_secs(60)).await.expect("the daemon answered within a minute");
    let send = |method: Method, path: &str, bearer: &str, body: Value| {
        let request = http.request(method, format!("http://127.0.0.1:{port}{path}")).bearer_auth(bearer).json(&body);
        async move {
            let r = request.send().await.unwrap();
            (r.status().as_u16(), r.text().await.unwrap_or_default())
        }
    };
    let section = |file: &str| json!({"kube": {"enabled": true, "kubectl": "/nonexistent/kubectl", "clusters": [{"name": "home", "kubeconfig": file, "context": "default"}]}});

    let (status, out) = send(Method::PUT, "/api/settings", &token, section("/etc/rancher/k3s/k3s.yaml")).await;
    assert!(status == 400 && out.contains("never reads /etc/rancher"), "{status} {out}");
    let (_, agent) = send(Method::POST, "/api/agent-tokens", &token, json!({"name": "walker"})).await;
    let agent = serde_json::from_str::<Value>(&agent).unwrap()["token"].as_str().expect("the agent token, shown once").to_string();
    let good = section("/nonexistent/kube.yaml");
    let (status, out) = send(Method::PUT, "/api/settings", &agent, good.clone()).await;
    assert!(status == 401 || status == 403, "an outside agent changed the settings: {status} {out}");
    let (status, out) = send(Method::PUT, "/api/settings", &token, good).await;
    assert_eq!(status, 200, "{out}");

    let (status, out) = send(Method::POST, "/api/agent/call", &agent, json!({"tool": "kube", "input": {"action": "clusters"}})).await;
    assert!(status == 403 || status == 404, "an outside agent called kube: {status} {out}");
}
