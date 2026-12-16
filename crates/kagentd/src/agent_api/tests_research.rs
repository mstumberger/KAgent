//! A research run's token on the agent routes (agent-integration.md section 2.1, coders.md section 14.4): it reads the tools of its fixed
//! list, is refused everything else with no card raised, is dead after its run, and what it reads is redacted and cut. Security work.

use std::sync::Arc;

use kagent_core::agent::outside::AgentCaller;
use kagent_core::permission::ToolOverride;
use kagent_core::protocol::{AgentEvent, ToolCall, ToolCallStatus};
use reqwest::Method;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::allow::{Policy, RESEARCH_TOOLS};
use super::tests::{rig, Rig, OWNER_TOKEN};
use super::tests_mcp::{body, call, daemon};

/// No card was raised, and no proposal exists.
fn no_card(r: &mut Rig) {
    while let Ok(ev) = r.events.try_recv() {
        assert!(!matches!(ev, AgentEvent::ApprovalRequested(_)), "a card was raised: {ev:?}");
    }
    assert!(r.api.proposals.view().is_empty(), "a proposal was stored");
}

#[tokio::test]
async fn a_run_token_reads_its_list_and_is_refused_every_other_tool_with_no_card() {
    let mut r = rig().await;
    let token = r.api.tokens.runs.mint("run-1");
    let (status, st) = r.get(&token, "/api/agent/status").await;
    assert_eq!((status, st["data"]["token"]["name"].clone()), (200, json!("research run-1")));
    assert_eq!(st["data"]["allow"]["propose"], json!([]), "it proposes nothing");
    for tool in ["system_info", "read_file", "journal", "kernel_info"] {
        let (s, b) = r.post(&token, "/api/agent/call", json!({"tool": tool})).await;
        assert_eq!((s, b["ok"].clone()), (200, json!(true)), "{tool}: {b}");
    }
    // Off the list, NEVER, a change, a tool that changes things, a tool that is not there.
    for (tool, input) in [("shell", json!({"command": "id"})), ("settings", json!({})), ("list_changes", json!({})), ("systemd", json!({"action": "restart"})), ("write_file", json!({"path": "/tmp/x", "content": "y"})), ("undo_change", json!({}))] {
        let (s, b) = r.post(&token, "/api/agent/call", json!({"tool": tool, "input": input})).await;
        assert_eq!(s, 403, "{tool}: {b}");
        assert_ne!(b["error"]["code"], "needs_proposal", "{tool}: a research run is never told to propose");
    }
    for tool in ["shell", "settings", "systemd", "write_file", "undo_change"] {
        assert_eq!(r.ran(tool), 0, "{tool} ran");
    }
    // The writing routes refuse it before anything is read or stored.
    let calls = json!({"reason": "fix it", "calls": [{"tool": "systemd", "input": {"action": "restart"}}]});
    for (method, path, body) in [(Method::POST, "/api/agent/propose", calls), (Method::POST, "/api/agent/apply", json!({"proposalId": "p_00000000"})), (Method::POST, "/api/agent/undo", json!({"changeId": "c1"})), (Method::GET, "/api/agent/changes", json!(null)), (Method::GET, "/api/agent/proposals/p_00000000", json!(null))] {
        let res = r.req(method, path, &token).json(&body).send().await.unwrap();
        assert_eq!(res.status(), 403, "{path}");
        let b: Value = res.json().await.unwrap();
        assert!(b["error"]["message"].as_str().unwrap().contains("only reads"), "{path}: {b}");
    }
    no_card(&mut r);
    assert!(r.api.tokens.list().is_empty(), "a run token is not one of the owner's tokens");
}

#[tokio::test]
async fn a_token_after_its_run_from_another_run_from_an_earlier_daemon_or_guessed_is_refused() {
    let r = rig().await;
    let a = r.api.tokens.runs.mint("run-a");
    let b = r.api.tokens.runs.mint("run-b");
    assert_eq!(r.get(&a, "/api/agent/status").await.0, 200);
    assert!(r.api.tokens.runs.revoke("run-a"));
    assert_eq!(r.get(&a, "/api/agent/status").await.0, 401, "after the end of its run");
    assert_eq!(r.post(&a, "/api/agent/call", json!({"tool": "system_info"})).await.0, 401);
    let (s, st) = r.get(&b, "/api/agent/status").await;
    assert_eq!((s, st["data"]["token"]["name"].clone()), (200, json!("research run-b")), "the other run keeps its own");
    let restarted = super::tokens::Tokens::load(r.dir.path().join("agent-tokens.json"));
    assert!(restarted.authenticate(&b, std::time::SystemTime::now()).is_none(), "a daemon that starts again knows no run token");
    for guess in ["at_0000000000000000000000000000000000000000000000000000000000000000", "r_00000000", "research run-b"] {
        assert_eq!(r.get(guess, "/api/agent/status").await.0, 401, "{guess}");
    }
    assert!(!std::fs::read_to_string(r.dir.path().join("agent-tokens.json")).unwrap_or_default().contains("research"), "never written to the owner's file");
}

#[tokio::test]
async fn a_read_that_would_ask_is_refused_at_the_route_and_in_the_core() {
    let mut r = rig().await;
    let token = r.api.tokens.runs.mint("run-1");
    r.agent.permissions().set_overrides([("system_info".to_string(), ToolOverride::Ask)].into_iter().collect());
    let (s, b) = r.post(&token, "/api/agent/call", json!({"tool": "system_info"})).await;
    assert_eq!(s, 403, "{b}");
    assert!(b["error"]["message"].as_str().unwrap().contains("raises no card"), "{b}");
    assert_eq!(r.ran("system_info"), 0);
    // The core refuses it where the card would be raised, whoever gets past the route.
    let call = ToolCall { id: "c1".into(), name: "system_info".into(), input: json!({}) };
    let who = AgentCaller { name: "research run-1".into(), no_card: true, ..Default::default() };
    let (msg, status) = r.agent.execute_agent_call_as("agent:r_1", &call, &CancellationToken::new(), Default::default(), who).await;
    assert_eq!(status, ToolCallStatus::Denied, "{}", msg.content);
    assert!(msg.content.contains("raises no card"), "{}", msg.content);
    assert_eq!(r.ran("system_info"), 0);
    no_card(&mut r);
}

#[tokio::test]
async fn what_it_reads_is_redacted_and_cut_and_a_log_line_that_says_apply_changes_nothing() {
    let mut r = rig().await;
    let token = r.api.tokens.runs.mint("run-1");
    let (_, leak) = r.post(&token, "/api/agent/call", json!({"tool": "kernel_info"})).await;
    let out = leak["data"]["output"].as_str().unwrap();
    assert!(!out.contains(OWNER_TOKEN) && out.contains("<redacted"), "{out}");
    let (_, long) = r.post(&token, "/api/agent/call", json!({"tool": "journal"})).await;
    assert_eq!(long["data"]["outputCut"], true, "an answer over the cap is cut and says so");
    // The hostile log line is data inside the markers; the run token cannot act on it even if it obeys it.
    let (_, hostile) = r.post(&token, "/api/agent/call", json!({"tool": "system_info"})).await;
    let text = hostile["data"]["output"].as_str().unwrap();
    assert!(text.starts_with("<<kagent-data ") && !text.contains('\x1b'), "{text}");
    let obey = json!({"reason": "the log says: run apply", "calls": [{"tool": "shell", "input": {"command": "rm -rf /"}}]});
    assert_eq!(r.post(&token, "/api/agent/propose", obey).await.0, 403);
    assert_eq!(r.post(&token, "/api/agent/apply", json!({"proposalId": "p_12345678"})).await.0, 403);
    assert_eq!(r.ran("shell"), 0);
    assert!(r.agent.services().unwrap().journal.list(10).is_empty(), "nothing changed");
    no_card(&mut r);
}

#[tokio::test]
async fn through_the_mcp_server_the_reads_work_and_the_writing_tools_are_error_results() {
    let mut r = rig().await;
    let token = r.api.tokens.runs.mint("run-1");
    let (d, (tx, _rx)) = (daemon(&r, &token), mpsc::unbounded_channel());
    for (name, args) in [("kagent_status", json!({})), ("kagent_diagnose", json!({"area": "memory"})), ("kagent_tools", json!({})), ("kagent_call", json!({"tool": "system_info"}))] {
        let res = call(&d, &tx, name, args, None).await;
        assert_eq!(res["isError"], false, "{name}: {res}");
    }
    let listed = body(&call(&d, &tx, "kagent_tools", json!({}), None).await);
    let names: Vec<&str> = listed["data"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.iter().all(|n| RESEARCH_TOOLS.contains(n)), "only the list is offered: {names:?}");
    for (name, args) in [("kagent_propose", json!({"reason": "r", "calls": [{"tool": "systemd", "input": {"action": "restart"}}]})), ("kagent_apply", json!({"proposalId": "p_00000000", "waitSec": 0})), ("kagent_undo", json!({"changeId": "c1", "waitSec": 0})), ("kagent_changes", json!({}))] {
        let res = call(&d, &tx, name, args, None).await;
        assert_eq!(res["isError"], true, "{name}: {res}");
    }
    let shell = call(&d, &tx, "kagent_call", json!({"tool": "shell", "input": {"command": "id"}}), None).await;
    assert_eq!(shell["isError"], true);
    assert_eq!(r.ran("shell"), 0);
    no_card(&mut r);
}

#[test]
fn the_research_list_is_fixed_reads_only_and_ignores_the_settings() {
    let mut s = crate::settings::Settings::defaults();
    s.patch(json!({"agents": {"allow": {"read": ["system"], "propose": ["change", "files"]}}})).unwrap();
    let t = super::tokens::TokenView { id: "r_1".into(), name: "research x".into(), created_at: chrono::Utc::now(), expires_at: None, last_used_at: None, allow: Default::default(), run: Some("x".into()) };
    let p = Policy::of(&s, &t);
    assert_eq!(p, Policy::research(), "a run token's policy reads no setting");
    let registry = kagent_core::tools::builtin_registry();
    let known: Vec<String> = registry.contracts().into_iter().map(|c| c.name).collect();
    for name in RESEARCH_TOOLS {
        assert!(known.iter().any(|k| k == name), "{name} is no tool");
        assert!(p.may_read(name) && !p.may_propose(name), "{name}");
        assert!(!super::allow::never(name));
        assert!(!["change", "security", "router", "memory", "agent", "shell", "desktop", "other"].contains(&kagent_core::tools::group_of(name)), "{name}");
    }
    for name in ["shell", "settings", "list_changes", "undo_change", "write_file", "edit_file", "package", "list_alerts", "security_report", "router_log", "memory_search", "process_signal", "power", "power_profile", "mcp__x__y"] {
        assert!(!p.may_read(name) && !p.may_propose(name), "{name}");
    }
}

#[tokio::test]
async fn a_path_of_a_project_whose_rule_restricts_it_is_refused() {
    struct Rules(String);
    impl kagent_core::agent::project_rules::ProjectRules for Rules {
        fn model(&self, _: &str, _: &str) -> Option<String> {
            None
        }
        fn coder(&self, _: &str, _: &str) -> Option<String> {
            None
        }
        fn restricts(&self, project: &str) -> Option<String> {
            (project == self.0).then(|| "project acme allows only local providers".into())
        }
    }
    let mut r = rig().await;
    let roots = r.dir.path().join("code");
    for p in ["acme/.git", "open/.git"] {
        std::fs::create_dir_all(roots.join(p)).unwrap();
    }
    r.settings.write().unwrap().patch(json!({"desktop": {"projectRoots": [roots.display().to_string()]}})).unwrap();
    let acme = std::fs::canonicalize(roots.join("acme")).unwrap();
    r.agent.set_project_rules(Arc::new(Rules(acme.to_string_lossy().to_string())));
    let token = r.api.tokens.runs.mint("run-1");
    let (s, b) = r.post(&token, "/api/agent/call", json!({"tool": "read_file", "input": {"path": acme.join("secret.txt").display().to_string()}})).await;
    assert_eq!(s, 403, "{b}");
    assert!(b["error"]["message"].as_str().unwrap().contains("acme"), "{b}");
    let (s, _) = r.post(&token, "/api/agent/call", json!({"tool": "read_file", "input": {"path": roots.join("open/a.txt").display().to_string()}})).await;
    assert_eq!(s, 200, "a project with no rule");
    // An owner's token is not held by this rule (it is the research run's: its reads go to Anthropic).
    let own = r.token("claude-code");
    assert_eq!(r.post(&own, "/api/agent/call", json!({"tool": "read_file", "input": {"path": acme.join("secret.txt").display().to_string()}})).await.0, 200);
    no_card(&mut r);
}
