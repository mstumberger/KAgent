//! Name scans of the doors that must not reach the owner's log to Jira (time-tracker.md section 13): a bot, a task or a run, a hook, an
//! outside agent and its MCP door, a capture key, voice, the `time` tool. They only read the sources for the names that write (the logbook,
//! `time_log`, the route's module), so they catch an obvious new caller and prove no more than that. What proves the doors: the route
//! through the real daemon (`crates/kagentd/tests/log_route.rs`: no `Origin`, another `Origin`, an agent token, a capture key and the setting
//! off are refused and the fake Jira saw nothing), the desktop tools (`kagent_core::tools::input`), the MCP and shell refusals
//! (`kagent_core::safety::worklog`, `mcp_client/tools_tests.rs`), the `settings` tool (`the_agent_cannot_switch_logging_on`) and the browser
//! tool (`browser/actions.rs`).

/// The sources of a module, by path.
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
