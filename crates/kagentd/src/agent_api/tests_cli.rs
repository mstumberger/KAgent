//! The `kagent` client against the routes (agent-integration.md section 7): the exit codes of real answers.

use serde_json::json;

use super::tests::rig;
use crate::agent_cli::args::{parse, Cmd};
use crate::agent_cli::client::Client;
use crate::agent_cli::{exit, run};

async fn kagent(base: &str, token: &str, line: &[&str]) -> (i32, serde_json::Value) {
    let parsed = parse(&line.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
    let (code, out) = run::run(parsed, &Client::at(base.to_string(), token.to_string()), true, |_| {}).await;
    (code, serde_json::from_str(&out).unwrap_or(json!({"text": out})))
}

#[tokio::test]
async fn the_command_reads_status_calls_a_read_only_tool_and_is_refused_the_rest_with_its_own_code() {
    let r = rig().await;
    let t = r.token("claude-code");
    let (code, b) = kagent(&r.base, &t, &["status"]).await;
    assert_eq!((code, b["data"]["token"]["name"].as_str()), (exit::OK, Some("claude-code")));
    let (code, b) = kagent(&r.base, &t, &["call", "system_info"]).await;
    assert_eq!((code, b["untrusted"].clone()), (exit::OK, json!(true)));
    let (code, _) = kagent(&r.base, &t, &["call", "systemd", "--json", "{\"action\":\"restart\"}"]).await;
    assert_eq!(code, exit::NEEDS_APPROVAL);
    let (code, _) = kagent(&r.base, &t, &["call", "shell", "--input", "{}"]).await;
    assert_eq!(code, exit::REFUSED);
    let (code, _) = kagent(&r.base, &t, &["call", "system_info", "--input", "{\"path\": 5}"]).await;
    assert_eq!(code, exit::USAGE);
    assert_eq!(r.ran("systemd") + r.ran("shell"), 0);
    let (code, _) = kagent(&r.base, &t, &["tools"]).await;
    assert_eq!(code, exit::OK);
    let (code, _) = kagent(&r.base, &t, &["changes"]).await;
    assert_eq!(code, exit::OK);
}

#[tokio::test]
async fn a_revoked_token_and_a_daemon_that_is_not_there_have_the_unreachable_code() {
    let r = rig().await;
    let t = r.token("codex");
    super::owner::revoke(&r.api, &r.id_of("codex")).unwrap();
    let (code, b) = kagent(&r.base, &t, &["status"]).await;
    assert_eq!((code, b["error"]["code"].as_str()), (exit::UNREACHABLE, Some("unauthorized")));
    let (code, b) = kagent("http://127.0.0.1:9", &t, &["status"]).await;
    assert_eq!((code, b["error"]["code"].as_str()), (exit::UNREACHABLE, Some("unreachable")));
    assert!(b["error"]["message"].as_str().unwrap().contains("Is the daemon running"));
    assert!(matches!(parse(&["status".to_string()]).unwrap().cmd, Cmd::Status));
}
