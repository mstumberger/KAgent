//! OpenCode (`opencode`), from its documentation only: the command is not installed on this machine, so no option here was
//! confirmed with `--help`. The adapter is therefore behind a check (`Coders::probe`): the installed version must print the
//! options below in `opencode run --help`; one that does not is "not supported" and is never started with a guess. The command is
//! `opencode run --format json`, the job on stdin (the documentation: piped input is added to the message), the agent `plan` or
//! `build`, and the permissions of the run in `OPENCODE_PERMISSION` (an inline JSON config). The stream is the JSON event
//! stream of `--format json`: `step_start`, `text`, `tool_use` (printed once the call is finished), `step_finish`, `error`.

use kagent_core::agent::children::{CoderMode, CoderTool};
use serde_json::{json, Map, Value};

use super::adapter::{content_text, reported_count, usage_limit, Adapter, Event, Launch, RunSpec, EDIT_COMMANDS};

pub struct OpenCode;

impl Adapter for OpenCode {
    fn tool(&self) -> CoderTool {
        CoderTool::Opencode
    }

    fn command(&self) -> &'static str {
        "opencode"
    }

    fn install_link(&self) -> &'static str {
        "https://opencode.ai"
    }

    fn probe_args(&self) -> &'static [&'static str] {
        &["run", "--help"]
    }

    fn required_options(&self) -> &'static [&'static str] {
        &["--format", "--model", "--agent"]
    }

    fn launch(&self, spec: &RunSpec) -> Launch {
        let mut args: Vec<String> = ["run", "--format", "json"].iter().map(|s| s.to_string()).collect();
        let agent = if spec.profile.mode == CoderMode::Plan { "plan" } else { "build" };
        args.extend(["--agent".into(), agent.into()]);
        if let Some(model) = spec.model() {
            args.extend(["--model".into(), model.into()]);
        }
        Launch { args, env: vec![("OPENCODE_PERMISSION".into(), permission_json(spec.profile.mode, spec.profile.skip_permissions))] }
    }

    fn parse_line(&self, line: &str) -> Option<Vec<Event>> {
        let v: Value = serde_json::from_str(line.trim()).ok()?;
        let mut out = Vec::new();
        if let Some(id) = v.get("sessionID").and_then(Value::as_str) {
            out.push(Event::Session(id.to_string()));
        }
        let part = v.get("part").unwrap_or(&Value::Null);
        match v.get("type").and_then(Value::as_str) {
            Some("text") => out.push(Event::Text(part.get("text").and_then(Value::as_str).unwrap_or_default().to_string())),
            Some("tool_use") => {
                let state = part.get("state").unwrap_or(&Value::Null);
                let id = part.get("callID").or_else(|| part.get("id")).and_then(Value::as_str).unwrap_or_default().to_string();
                out.push(Event::Call { id: id.clone(), name: part.get("tool").and_then(Value::as_str).unwrap_or("tool").to_string(), input: state.get("input").cloned().unwrap_or(Value::Null) });
                let failed = state.get("status").and_then(Value::as_str) == Some("error");
                let text = if failed { content_text(state.get("error").unwrap_or(&Value::Null)) } else { content_text(state.get("output").unwrap_or(&Value::Null)) };
                out.push(Event::Result { id, text, is_error: failed });
            }
            Some("step_finish") => {
                out.push(Event::Turn(part.get("cost").and_then(Value::as_f64)));
                out.push(Event::Tokens { input: reported_count(part.pointer("/tokens/input")), output: reported_count(part.pointer("/tokens/output")) });
            }
            Some("error") => {
                let e = v.get("error").unwrap_or(&Value::Null);
                let message = e.pointer("/data/message").or_else(|| e.get("message")).and_then(Value::as_str).or_else(|| e.get("name").and_then(Value::as_str)).unwrap_or("the tool reported an error");
                out.push(Event::Error(message.to_string()));
            }
            _ => {}
        }
        if out.is_empty() {
            out.push(Event::Ignored);
        }
        Some(out)
    }

    fn has_result_line(&self) -> bool {
        false
    }

    fn usage_limit(&self, text: &str) -> Option<String> {
        usage_limit(text)
    }
}

/// `OPENCODE_PERMISSION`: nothing outside the  no web, and per mode what may be changed or run. `plan` changes and runs
/// nothing; `edit` edits and runs the commands of the allowlist only.
pub fn permission_json(mode: CoderMode, skip: bool) -> String {
    let mut p = Map::new();
    p.insert("external_directory".into(), json!("deny"));
    p.insert("webfetch".into(), json!("deny"));
    if skip {
        // A profile the owner made and marked: the tool asks nothing.
        return json!({"edit": "allow", "bash": "allow", "webfetch": "allow", "external_directory": "allow"}).to_string();
    }
    match mode {
        // A research profile is Claude Code's only; the runner refuses it for another tool, and here it could do nothing either.
        CoderMode::Plan | CoderMode::Research => {
            p.insert("edit".into(), json!("deny"));
            p.insert("bash".into(), json!("deny"));
        }
        CoderMode::Edit => {
            p.insert("edit".into(), json!("allow"));
            let mut bash = Map::new();
            bash.insert("*".into(), json!("deny"));
            for c in EDIT_COMMANDS.iter().chain(["git status"].iter()) {
                bash.insert(format!("{c}*"), json!("allow"));
            }
            p.insert("bash".into(), Value::Object(bash));
        }
    }
    Value::Object(p).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::agent::children::CoderProfile;

    /// From the documentation of `opencode run --format json`, not recorded: the command is not installed here.
    const SAMPLE: &str = include_str!("fixtures/opencode-run.jsonl");

    fn launch(mode: CoderMode, model: Option<&str>) -> Launch {
        let p = CoderProfile { name: format!("opencode-{}", mode.id()), description: String::new(), tool: CoderTool::Opencode, mode, model: String::new(), skip_permissions: false };
        OpenCode.launch(&RunSpec { profile: &p, model, run_id: "r", deny: &[], mcp_config: None, resume: None })
    }

    #[test]
    fn the_command_uses_only_the_options_the_probe_requires() {
        let (plan, edit) = (launch(CoderMode::Plan, None), launch(CoderMode::Edit, Some("anthropic/claude-sonnet-4-5")));
        assert_eq!(&plan.args[..3], ["run", "--format", "json"]);
        assert!(plan.args.windows(2).any(|w| w == ["--agent", "plan"]) && edit.args.windows(2).any(|w| w == ["--agent", "build"]));
        assert!(edit.args.windows(2).any(|w| w == ["--model", "anthropic/claude-sonnet-4-5"]));
        for needed in OpenCode.required_options() {
            assert!(edit.args.iter().any(|a| a == needed), "{needed}");
        }
        assert_eq!(OpenCode.probe_args(), ["run", "--help"]);
    }

    #[test]
    fn plan_runs_and_changes_nothing_and_edit_runs_only_the_allowlist() {
        let plan: Value = serde_json::from_str(&launch(CoderMode::Plan, None).env[0].1).unwrap();
        assert_eq!((plan["edit"].as_str(), plan["bash"].as_str(), plan["external_directory"].as_str()), (Some("deny"), Some("deny"), Some("deny")));
        let edit: Value = serde_json::from_str(&launch(CoderMode::Edit, None).env[0].1).unwrap();
        assert_eq!(edit["edit"], "allow");
        assert_eq!((edit["bash"]["*"].as_str(), edit["bash"]["cargo test*"].as_str(), edit["bash"]["git status*"].as_str()), (Some("deny"), Some("allow"), Some("allow")));
        assert_eq!(edit["external_directory"], "deny");
    }

    #[test]
    fn the_event_stream_becomes_calls_results_text_and_a_cost() {
        let ev: Vec<Event> = SAMPLE.lines().flat_map(|l| OpenCode.parse_line(l).unwrap_or_default()).collect();
        assert!(ev.contains(&Event::Session("ses_123".into())));
        assert!(ev.iter().any(|e| matches!(e, Event::Call { name, id, .. } if name == "bash" && id == "call_1")));
        assert!(ev.iter().any(|e| matches!(e, Event::Result { id, text, is_error: false } if id == "call_1" && text.contains("2 passed"))));
        assert!(ev.iter().any(|e| matches!(e, Event::Result { id, is_error: true, .. } if id == "call_2")));
        assert!(ev.iter().any(|e| matches!(e, Event::Text(t) if t == "Added the test.")));
        assert!(ev.contains(&Event::Turn(Some(0.003))));
        assert!(ev.iter().any(|e| matches!(e, Event::Error(m) if m.contains("Rate limit"))));
        assert_eq!(OpenCode.parse_line("not json"), None);
    }
}
