//! The doors that must not reach the owner's log to Jira (time-tracker.md section 13, the rule), one test each: an agent token and a capture
//! key on the route, a bot, a task or a run, a hook, an outside agent and its MCP door, voice, the `time` tool. The `settings` tool is in
//! `settings_tool/tests.rs` (`the_agent_cannot_switch_logging_on`), the browser tool in `browser/actions.rs`, the window's `Origin` in
//! `worklog/tests_log_more.rs`.

use serde_json::json;

const DAY: &str = "2026-11-27";
/// The route as `server.rs` mounts it. A constant, so the route walk (`route_walk_tests.rs`), which reads every file that is not named as a
/// test, does not take this test's stand-in router for a production route.
const LOG_ROUTE: &str = "/time/day/{date}/log";

/// The owner's door: an agent token is 403, a run token too, a capture key is no bearer token, and nothing reaches the handler.
#[tokio::test]
async fn an_agent_token_and_a_capture_key_are_refused_on_the_log_route() {
    use axum::routing::any;
    let owner = "owner-token-for-the-test-0123456789";
    let app: axum::Router<()> = crate::server::guard_api(axum::Router::new().route(LOG_ROUTE, any(|| async { "reached" })), std::sync::Arc::new(owner.to_string()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let c = reqwest::Client::new();
    let url = format!("{base}/time/day/{DAY}/log");
    let send = |t: Option<&str>| {
        let b = c.post(&url).header("origin", "http://127.0.0.1:7878").json(&json!({}));
        match t {
            Some(t) => b.bearer_auth(t),
            None => b,
        }
    };
    assert_eq!(send(None).send().await.unwrap().status(), 401);
    assert_eq!(send(Some("at_0123456789abcdef")).send().await.unwrap().status(), 403, "an agent token");
    assert_eq!(send(Some("ck_0123456789abcdef")).send().await.unwrap().status(), 401, "a capture key");
    assert_eq!(send(Some(owner)).send().await.unwrap().text().await.unwrap(), "reached");
    server.abort();
}

fn sources_under(dir: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    fn walk(p: &std::path::Path, out: &mut Vec<(String, String)>) {
        if p.is_file() {
            if p.extension().is_some_and(|x| x == "rs") {
                out.push((p.display().to_string(), std::fs::read_to_string(p).unwrap()));
            }
            return;
        }
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            walk(&e.path(), out);
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    walk(&src.join(dir), &mut out);
    walk(&src.join(format!("{dir}.rs")), &mut out);
    assert!(!out.is_empty(), "{dir} has sources");
    out
}

const WRITE_NAMES: [&str; 8] = ["time_log", "logbook", "confirmed_add", "confirmed_update", "confirmed_delete", "add_worklog", "/time/day/", "log_http"];

fn none_in(dir: &str) {
    for (path, text) in sources_under(dir) {
        for word in WRITE_NAMES {
            assert!(!text.contains(word), "{path} mentions {word}: only the owner's window logs to Jira");
        }
    }
}

#[test]
fn a_bot_cannot_log() {
    none_in("bots");
}

#[test]
fn a_task_or_a_run_cannot_log() {
    none_in("tasks");
    none_in("runs");
}

#[test]
fn a_hook_cannot_log() {
    none_in("hooks");
}

#[test]
fn an_outside_agent_its_mcp_door_and_a_capture_key_cannot_log() {
    none_in("agent_api");
    none_in("agent_cli");
    none_in("mcp_client");
    none_in("capture");
    let routes = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/agent_api/routes.rs")).unwrap();
    assert!(!routes.contains("/time/"), "the agent door has no time route");
}

#[test]
fn voice_and_the_live_session_cannot_log() {
    none_in("live");
}

#[test]
fn the_time_tool_has_no_write_action() {
    none_in("tracker/tool");
    let tool = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tracker/tool.rs")).unwrap();
    assert!(tool.contains(r#""enum":["today","day","week","month","evidence"]"#), "the actions are reads");
}
