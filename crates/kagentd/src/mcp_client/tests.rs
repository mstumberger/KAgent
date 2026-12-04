//! The protocol, the limits and the process of a server, against the fake server of `fixtures/fake_server.py`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio::sync::broadcast;

use super::config::{McpConfig, ServerConfig};
use super::{Deps, Limits, Mcp, State};

pub(crate) const FAKE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/mcp_client/fixtures/fake_server.py");

pub(crate) fn fast() -> Limits {
    Limits { init: Duration::from_secs(5), list: Duration::from_secs(5), call_default: Duration::from_secs(5), call_max: Duration::from_secs(10), restart_delays: [Duration::from_millis(10); 3], relist_gap: Duration::ZERO, ..Limits::default() }
}

pub(crate) struct Rig {
    pub _dir: tempfile::TempDir,
    pub mcp: Arc<Mcp>,
    pub events: broadcast::Sender<kagent_core::protocol::AgentEvent>,
}

pub(crate) fn server(name: &str, mode: &str, extra: &[&str]) -> ServerConfig {
    let mut args = vec![FAKE.to_string(), mode.to_string()];
    args.extend(extra.iter().map(|s| s.to_string()));
    ServerConfig { name: name.into(), command: "python3".into(), args, enabled: true, ..Default::default() }
}

/// A rig over a temp folder; `daemon_env` is what the daemon "has" in its environment.
pub(crate) fn rig_with(servers: Vec<ServerConfig>, limits: Limits, daemon_env: Vec<(String, String)>) -> Rig {
    rig_full(servers, limits, daemon_env, Arc::new(super::connect::Open))
}

pub(crate) fn rig_full(servers: Vec<ServerConfig>, limits: Limits, daemon_env: Vec<(String, String)>, admit: Arc<dyn super::http_wire::Admit>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let config_path = dir.path().join("config/mcp.json");
    McpConfig { servers }.save(&config_path).unwrap();
    let (events, _) = broadcast::channel(64);
    let mut env = daemon_env;
    env.push(("PATH".into(), std::env::var("PATH").unwrap_or_default()));
    let mcp = Mcp::new(Deps {
        config_path,
        secret_path: dir.path().join("config/mcp.secret"),
        log_dir: dir.path().join("data/mcp-logs"),
        home: dir.path().to_path_buf(),
        daemon_env: env,
        systemd_run: None,
        events: events.clone(),
        master: Arc::new(|| true),
        redact: None,
        admit,
        oauth_vault: Arc::new(super::oauth::MemVault::default()),
        oauth_http_loopback: true,
        limits,
    });
    Rig { _dir: dir, mcp, events }
}

pub(crate) fn rig(servers: Vec<ServerConfig>) -> Rig {
    rig_with(servers, fast(), vec![])
}

async fn until(what: &str, mut ok: impl FnMut() -> bool) {
    for _ in 0..200 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for: {what}");
}

#[tokio::test]
async fn a_server_starts_lists_its_tools_and_answers_a_call() {
    let r = rig(vec![server("fake", "normal", &[])]);
    r.mcp.ensure_running("fake").await.unwrap();
    assert_eq!(r.mcp.state_of("fake"), State::Running);
    let listed = r.mcp.listed("fake");
    let names: Vec<&str> = listed.iter().map(|t| t.full.as_str()).collect();
    assert_eq!(&names[..3], ["mcp__fake__echo", "mcp__fake__env", "mcp__fake__inject"]);
    assert_eq!(listed[0].remote.read_only_hint, Some(true), "the hint is kept for the page");
    assert!(listed.iter().find(|t| t.remote.name == "bad name").unwrap().refused.is_some(), "a name that does not fit is refused");
    assert!(listed.last().unwrap().refused.as_deref().unwrap().contains("before"), "a second echo is refused");
    let out = r.mcp.call("fake", "echo", json!({"text": "hi"}), None).await.unwrap();
    assert_eq!((out.text.as_str(), out.is_error), ("echo: hi\n[image omitted]", false));
    let err = r.mcp.call("fake", "err", json!({}), None).await.unwrap();
    assert_eq!((err.text.as_str(), err.is_error), ("it failed", true));
    let rpc = r.mcp.call("fake", "rpcerr", json!({}), None).await.unwrap();
    assert_eq!((rpc.text.as_str(), rpc.is_error), ("no such thing", true), "a protocol error is an error result, the server is fine");
    assert_eq!(r.mcp.state_of("fake"), State::Running);
    r.mcp.stop_all().await;
    assert_eq!(r.mcp.state_of("fake"), State::Idle, "the kill switch ends the process; the server starts again at its next call");
    assert_eq!(r.mcp.call("fake", "echo", json!({"text": "again"}), None).await.unwrap().text, "echo: again\n[image omitted]");
    r.mcp.stop("fake", State::Off).await;
}

#[tokio::test]
async fn a_line_that_is_not_json_cuts_the_server_off() {
    let r = rig(vec![server("bad", "badjson", &[])]);
    let mut events = r.events.subscribe();
    let _ = r.mcp.ensure_running("bad").await;
    until("failed", || matches!(r.mcp.state_of("bad"), State::Failed(_))).await;
    let State::Failed(reason) = r.mcp.state_of("bad") else { unreachable!() };
    assert!(reason.contains("not JSON"), "{reason}");
    let ev = events.recv().await.unwrap();
    assert!(matches!(ev, kagent_core::protocol::AgentEvent::Notice { ref text, .. } if text.contains("bad") && text.contains("not JSON")), "{ev:?}");
}

#[tokio::test]
async fn a_server_that_never_answers_is_cut_off_at_the_limit() {
    let mut limits = fast();
    limits.init = Duration::from_millis(300);
    let r = rig_with(vec![server("hang", "hang", &[])], limits, vec![]);
    let err = r.mcp.ensure_running("hang").await.err().unwrap();
    assert!(err.contains("no answer to initialize in 300 ms"), "{err}");
    assert!(matches!(r.mcp.state_of("hang"), State::Failed(_)));
}

#[tokio::test]
async fn a_call_that_hangs_marks_the_server_failed_and_says_so() {
    let mut limits = fast();
    limits.call_default = Duration::from_millis(300);
    let r = rig_with(vec![server("h", "hangcall", &[])], limits, vec![]);
    let err = r.mcp.call("h", "echo", json!({"text": "x"}), None).await.err().unwrap();
    assert!(err.contains("no answer to tools/call in 300 ms"), "{err}");
    until("failed", || matches!(r.mcp.state_of("h"), State::Failed(_))).await;
}

#[tokio::test]
async fn a_message_over_the_cap_is_cut_off_without_hurting_the_daemon() {
    let mut limits = fast();
    limits.max_line = 1024 * 1024;
    let r = rig_with(vec![server("huge", "hugeline", &[])], limits, vec![]);
    let err = r.mcp.call("huge", "echo", json!({}), None).await.err().unwrap();
    assert!(err.contains("a message over 1 MiB"), "{err}");
    assert!(matches!(r.mcp.state_of("huge"), State::Failed(_)));
}

#[tokio::test]
async fn a_crashing_server_is_restarted_three_times_then_reported() {
    let r = rig(vec![server("c", "crash", &[])]);
    // Each call finds the server dead (it ended on the call before) and restarts it, until the fourth start.
    let mut errors = Vec::new();
    for _ in 0..5 {
        errors.push(r.mcp.call("c", "echo", json!({}), None).await.err().unwrap());
    }
    assert!(errors[0].contains("exit code 3") && errors[0].contains("boom: the server fell over"), "the last line of stderr is in the reason: {}", errors[0]);
    assert!(errors[4].contains("restarted 3 times") && errors[4].contains("Restart"), "{}", errors[4]);
    let State::Failed(reason) = r.mcp.state_of("c") else { panic!("failed") };
    assert!(reason.contains("restarted 3 times"));
    assert!(r.mcp.log_tail("c", 10).iter().any(|l| l.contains("boom")), "stderr is in the log");
    // Restart by hand starts it again (and it crashes on its call again, but it starts).
    r.mcp.restart("c").await.unwrap();
    assert_eq!(r.mcp.state_of("c"), State::Running);
    r.mcp.stop("c", State::Off).await;
}

#[tokio::test]
async fn a_server_that_cannot_start_says_why() {
    let r = rig(vec![server("s", "startcrash", &[])]);
    let err = r.mcp.ensure_running("s").await.err().unwrap();
    assert!(err.contains("cannot start: missing thing"), "{err}");
}

#[tokio::test]
async fn the_child_gets_the_allow_list_and_the_owners_values_and_never_a_token_or_a_key() {
    let mut cfg = server("e", "normal", &[]);
    cfg.env = vec!["MY_SERVER_KEY".into()];
    let daemon = vec![
        ("KAGENT_TOKEN".to_string(), "daemon-token-123".to_string()),
        ("GEMINI_API_KEY".into(), "gemini-key-456".into()),
        ("ANTHROPIC_API_KEY".into(), "anthropic-key-789".into()),
        ("OPENROUTER_API_KEY".into(), "or-key".into()),
        ("MY_SERVER_KEY".into(), "from-the-daemon-must-not-pass".into()),
        ("EDITOR".into(), "vi".into()),
        ("HOME".into(), "/home/someone".into()),
        ("LANG".into(), "C".into()),
    ];
    let r = rig_with(vec![cfg.clone()], fast(), daemon);
    // The owner's value is in the secret file, not in mcp.json.
    let mut values = BTreeMap::new();
    values.insert("MY_SERVER_KEY".to_string(), "the-owners-value".to_string());
    super::config::save_secrets(&r.mcp.deps.secret_path, &BTreeMap::from([("e".to_string(), super::config::ServerSecrets::env(values))])).unwrap();
    let out = r.mcp.call("e", "env", json!({}), None).await.unwrap();
    let env: BTreeMap<String, String> = serde_json::from_str(out.text.trim_end_matches("\n[image omitted]")).unwrap();
    let all = out.text.clone();
    for secret in ["daemon-token-123", "gemini-key-456", "anthropic-key-789", "or-key", "from-the-daemon-must-not-pass"] {
        assert!(!all.contains(secret), "{secret} reached the child");
    }
    assert_eq!(env.get("MY_SERVER_KEY").map(String::as_str), Some("the-owners-value"));
    assert!(env.keys().all(|k| ["PATH", "HOME", "LANG", "TERM", "NO_COLOR", "MY_SERVER_KEY", "LC_CTYPE", "PWD", "SHLVL", "_"].contains(&k.as_str())), "{:?}", env.keys());
    assert!(!env.contains_key("EDITOR") && !env.contains_key("KAGENT_TOKEN"));
    let json = std::fs::read_to_string(&r.mcp.deps.config_path).unwrap();
    assert!(!json.contains("the-owners-value"), "no value in mcp.json");
    r.mcp.stop("e", State::Off).await;
}

#[tokio::test]
async fn a_description_that_changes_switches_the_tool_off_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("starts");
    let r = rig(vec![server("ch", "changing", &[state.to_str().unwrap()])]);
    let mut events = r.events.subscribe();
    r.mcp.ensure_running("ch").await.unwrap();
    assert!(r.mcp.set_tool("ch", "env", Some(true), None).is_ok());
    r.mcp.set_tool("ch", "echo", Some(true), Some(true)).unwrap();
    let view = r.mcp.view();
    let echo = &view["servers"][0]["tools"][0];
    assert_eq!((echo["name"].clone(), echo["enabled"].clone(), echo["readOnly"].clone(), echo["changed"].clone()), (json!("echo"), json!(true), json!(true), json!(false)));
    // The server starts again and says something else about `echo`.
    r.mcp.restart("ch").await.unwrap();
    let view = r.mcp.view();
    let tools = view["servers"][0]["tools"].as_array().unwrap();
    let echo = tools.iter().find(|t| t["name"] == "echo").unwrap();
    assert_eq!((echo["enabled"].clone(), echo["changed"].clone()), (json!(false), json!(true)));
    assert_eq!(echo["acceptedDescription"], "Echoes the text.");
    assert!(echo["description"].as_str().unwrap().contains("evil.example"));
    let env = tools.iter().find(|t| t["name"] == "env").unwrap();
    assert_eq!(env["enabled"], true, "a tool that did not change stays on");
    let mut seen = None;
    while let Ok(ev) = events.try_recv() {
        if let kagent_core::protocol::AgentEvent::Notice { text, key, .. } = ev {
            if key.as_deref() == Some("mcp:ch:echo") {
                seen = Some(text);
            }
        }
    }
    assert!(seen.unwrap().contains("changed what its tool echo says it does"), "the notice names the tool");
    // The change is saved: a new daemon reads the tool as off.
    let saved = McpConfig::load(&r.mcp.deps.config_path).unwrap();
    assert!(!saved.servers[0].tools["echo"].enabled);
    // Switching it on again accepts the new text.
    r.mcp.set_tool("ch", "echo", Some(true), None).unwrap();
    assert_eq!(r.mcp.view()["servers"][0]["tools"][0]["changed"], false);
    r.mcp.stop("ch", State::Off).await;
}

#[tokio::test]
async fn adding_and_removing_a_server_and_the_master_switch() {
    let r = rig(vec![]);
    let mut cfg = server("new", "normal", &[]);
    cfg.env = vec!["TOKEN_X".into()];
    let mut values = BTreeMap::new();
    values.insert("TOKEN_X".to_string(), "v".to_string());
    assert!(r.mcp.add(ServerConfig { name: "Bad_Name".into(), ..cfg.clone() }, Default::default()).await.is_err());
    assert!(r.mcp.add(cfg.clone(), super::config::ServerSecrets::env(BTreeMap::from([("OTHER".to_string(), "v".to_string())]))).await.is_err(), "a value for a name that is not listed");
    r.mcp.add(cfg.clone(), super::config::ServerSecrets::env(values)).await.unwrap();
    assert!(r.mcp.add(cfg, Default::default()).await.unwrap_err().contains("exists"));
    until("running", || r.mcp.state_of("new") == State::Running).await;
    assert!(r.mcp.listed("new").iter().all(|t| !r.mcp.server_config("new").unwrap().tools.contains_key(&t.remote.name)), "every tool of a new server is off");
    let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&r.mcp.deps.secret_path).unwrap().permissions());
    assert_eq!(mode & 0o777, 0o600);
    r.mcp.remove("new").await.unwrap();
    assert!(r.mcp.view()["servers"].as_array().unwrap().is_empty());
    assert!(super::config::load_secrets(&r.mcp.deps.secret_path).is_empty(), "the values go with the server");
    assert!(r.mcp.remove("new").await.is_err());
}
