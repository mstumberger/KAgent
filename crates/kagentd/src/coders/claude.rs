//! Claude Code (`claude`), coders.md section 1. Run as `claude -p --output-format stream-json --verbose`, the job on stdin.
//! Every option here is printed by `claude --help` of 2.1.332 on this machine; the stream is the one the headless-mode
//! documentation describes (`system`, `assistant`, `user`, `result` lines). The fixtures are written from that, not recorded.

use kagent_core::agent::children::{CoderMode, CoderTool};
use serde_json::{json, Value};

use super::adapter::{content_text, reported_count, usage_limit, Adapter, Event, Launch, RunSpec, Verdict, EDIT_COMMANDS};

pub struct Claude;

impl Adapter for Claude {
    fn tool(&self) -> CoderTool {
        CoderTool::Claude
    }

    fn command(&self) -> &'static str {
        "claude"
    }

    fn install_link(&self) -> &'static str {
        "https://docs.claude.com/en/docs/claude-code/setup"
    }

    fn probe_args(&self) -> &'static [&'static str] {
        &["--help"]
    }

    fn required_options(&self) -> &'static [&'static str] {
        &["--output-format", "--permission-mode", "--permission-prompts", "--session-id", "--settings", "--allowedTools"]
    }

    fn launch(&self, spec: &RunSpec) -> Launch {
        let mut args: Vec<String> = ["-p", "--output-format", "stream-json", "--verbose", "--session-id"].iter().map(|s| s.to_string()).collect();
        args.push(spec.run_id.to_string());
        // `plan` and `edit` pass `--permission-prompts none`: what would prompt is denied, nobody can be asked (coders.md section 3).
        let mode = if spec.profile.mode == CoderMode::Plan { "plan" } else { "acceptEdits" };
        args.extend(["--permission-mode".into(), mode.into(), "--permission-prompts".into(), "none".into()]);
        args.extend(["--settings".into(), settings_json(spec.deny)]);
        if spec.profile.mode == CoderMode::Edit {
            args.push("--allowedTools".into());
            args.push(EDIT_COMMANDS.iter().map(|c| format!("Bash({c}:*)")).chain(["Bash(git status)".to_string()]).collect::<Vec<_>>().join(","));
        }
        if let Some(model) = spec.model() {
            args.extend(["--model".into(), model.into()]);
        }
        // A flag that skips the tool's own checks exists only for a profile the owner made and marked so (S36).
        if spec.profile.skip_permissions {
            args.push("--dangerously-skip-permissions".into());
        }
        Launch { args, env: Vec::new() }
    }

    fn parse_line(&self, line: &str) -> Option<Vec<Event>> {
        parse_stream(line)
    }
}

/// `--settings`: KAgent's own folders are denied to the file tools of the coder (`permissions.deny`; an absolute path starts
/// with `//` in a rule).
pub fn settings_json(deny: &[std::path::PathBuf]) -> String {
    let rules: Vec<String> = deny.iter().flat_map(|d| ["Read", "Edit"].map(|tool| format!("{tool}(/{}/**)", d.display()))).collect();
    json!({"permissions": {"deny": rules}}).to_string()
}

/// One line of the stream (also the stream of tools whose flags and envelope follow it). `None` for a line that is not JSON.
pub fn parse_stream(line: &str) -> Option<Vec<Event>> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    let mut out = Vec::new();
    match v.get("type").and_then(Value::as_str) {
        Some("system") => {
            if let Some(id) = v.get("session_id").and_then(Value::as_str) {
                out.push(Event::Session(id.to_string()));
            }
            if let Some(model) = v.get("model").and_then(Value::as_str) {
                out.push(Event::Model(model.to_string()));
            }
        }
        Some("assistant") => {
            for block in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => out.push(Event::Text(block.get("text").and_then(Value::as_str).unwrap_or_default().to_string())),
                    Some("tool_use") => out.push(Event::Call {
                        id: block.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
                        name: block.get("name").and_then(Value::as_str).unwrap_or("tool").to_string(),
                        input: block.get("input").cloned().unwrap_or(Value::Null),
                    }),
                    _ => {}
                }
            }
            out.push(Event::Turn(None));
        }
        Some("user") => {
            for block in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                if block.get("type").and_then(Value::as_str) == Some("tool_result") {
                    out.push(Event::Result {
                        id: block.get("tool_use_id").and_then(Value::as_str).unwrap_or_default().to_string(),
                        text: content_text(block.get("content").unwrap_or(&Value::Null)),
                        is_error: block.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                    });
                }
            }
        }
        Some("result") => out.push(Event::Final(verdict(&v))),
        _ => {}
    }
    if out.is_empty() {
        out.push(Event::Ignored);
    }
    Some(out)
}

fn verdict(v: &Value) -> Verdict {
    let subtype = v.get("subtype").and_then(Value::as_str).unwrap_or_default();
    let is_error = v.get("is_error").and_then(Value::as_bool).unwrap_or(false);
    let text = v.get("result").and_then(Value::as_str).unwrap_or_default().to_string();
    let denied = v
        .get("permission_denials")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|d| {
            let tool = d.get("tool_name").and_then(Value::as_str).unwrap_or("tool");
            let arg = d.get("tool_input").map(|i| super::adapter::summary(tool, i)).unwrap_or_default();
            if arg == tool { tool.to_string() } else { format!("{tool}({})", arg.trim_start_matches(&format!("{tool}: "))) }
        })
        .collect();
    let ok = subtype == "success" && !is_error;
    let error = (!ok).then(|| match subtype {
        "error_max_turns" => "the tool stopped at its turn limit".to_string(),
        "error_during_execution" => "the tool failed while it worked".to_string(),
        _ if !text.trim().is_empty() => text.trim().to_string(),
        _ => format!("the tool reported an error ({})", if subtype.is_empty() { "no subtype" } else { subtype }),
    });
    Verdict {
        ok,
        limit: if ok { None } else { usage_limit(&text) },
        text,
        error,
        turns: v.get("num_turns").and_then(Value::as_u64),
        cost: v.get("total_cost_usd").and_then(Value::as_f64),
        // From documentation, not recorded: the `usage` object of the result line (cached input is not added).
        input_tokens: reported_count(v.pointer("/usage/input_tokens")),
        output_tokens: reported_count(v.pointer("/usage/output_tokens")),
        denied,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::agent::children::CoderProfile;
    use std::path::PathBuf;

    /// From the headless-mode documentation and `claude --help` (2.1.332), not recorded from a run.
    pub const SAMPLE: &str = include_str!("fixtures/claude-edit.jsonl");
    const LIMIT: &str = include_str!("fixtures/claude-limit.jsonl");

    fn profile(mode: CoderMode, skip: bool) -> CoderProfile {
        CoderProfile { name: format!("claude-{}", mode.id()), description: String::new(), tool: CoderTool::Claude, mode, model: String::new(), skip_permissions: skip }
    }

    fn argv(mode: CoderMode, skip: bool, model: Option<&str>) -> Vec<String> {
        let p = profile(mode, skip);
        let deny = [PathBuf::from("/home/o/.config/kagent"), PathBuf::from("/home/o/.local/share/kagent")];
        Claude.launch(&RunSpec { profile: &p, model, run_id: "11111111-2222-3333-4444-555555555555", deny: &deny }).args
    }

    fn events(text: &str) -> Vec<Event> {
        text.lines().flat_map(|l| Claude.parse_line(l).unwrap_or_default()).collect()
    }

    #[test]
    fn every_option_of_the_command_is_one_the_help_lists() {
        let args = argv(CoderMode::Edit, false, Some("sonnet"));
        for needed in Claude.required_options() {
            assert!(args.iter().any(|a| a == needed), "{needed} in {args:?}");
        }
        assert_eq!(&args[..5], ["-p", "--output-format", "stream-json", "--verbose", "--session-id"]);
        assert!(args.windows(2).any(|w| w == ["--model", "sonnet"]));
        let (plan, edit) = (argv(CoderMode::Plan, false, None), argv(CoderMode::Edit, false, None));
        assert!(plan.windows(2).any(|w| w == ["--permission-mode", "plan"]) && !plan.contains(&"--allowedTools".to_string()));
        assert!(edit.windows(2).any(|w| w == ["--permission-mode", "acceptEdits"]));
        let allowed = &edit[edit.iter().position(|a| a == "--allowedTools").unwrap() + 1];
        assert!(allowed.contains("Bash(cargo test:*)") && allowed.ends_with("Bash(git status)"));
        assert!(plan.windows(2).any(|w| w == ["--permission-prompts", "none"]) && edit.windows(2).any(|w| w == ["--permission-prompts", "none"]));
    }

    #[test]
    fn the_folders_of_kagent_are_denied_to_the_file_tools_and_no_flag_skips_the_checks() {
        let args = argv(CoderMode::Edit, false, None);
        let settings = &args[args.iter().position(|a| a == "--settings").unwrap() + 1];
        let v: Value = serde_json::from_str(settings).unwrap();
        let deny = v.pointer("/permissions/deny").unwrap().as_array().unwrap();
        assert!(deny.iter().any(|r| r == "Read(//home/o/.config/kagent/**)") && deny.iter().any(|r| r == "Edit(//home/o/.local/share/kagent/**)"));
        for mode in [CoderMode::Plan, CoderMode::Edit] {
            assert!(!argv(mode, false, None).iter().any(|a| a.contains("dangerously") || a.contains("bypass")), "no shipped profile skips the checks");
        }
        assert!(argv(CoderMode::Edit, true, None).contains(&"--dangerously-skip-permissions".to_string()), "only a profile the owner marked");
    }

    #[test]
    fn a_run_with_text_calls_and_results_becomes_events() {
        let ev = events(SAMPLE);
        assert_eq!(ev[0], Event::Session("11111111-2222-3333-4444-555555555555".into()));
        assert_eq!(ev[1], Event::Model("claude-sonnet-4-5".into()));
        assert!(ev.iter().any(|e| matches!(e, Event::Text(t) if t.starts_with("I will look"))));
        assert!(ev.iter().any(|e| matches!(e, Event::Call { name, id, .. } if name == "Bash" && id == "toolu_1")));
        assert!(ev.iter().any(|e| matches!(e, Event::Result { id, is_error: false, text } if id == "toolu_1" && text.contains("test result: ok"))));
        assert!(ev.iter().any(|e| matches!(e, Event::Result { id, is_error: true, .. } if id == "toolu_3")), "a refused call is a result with is_error");
        let Some(Event::Final(v)) = ev.last() else { panic!("{ev:?}") };
        assert!(v.ok && v.turns == Some(5) && (v.cost.unwrap() - 0.1234).abs() < 1e-9);
        assert_eq!(v.denied, vec!["Bash(cargo publish)".to_string()]);
        assert!(v.text.starts_with("Added the test"));
    }

    #[test]
    fn each_result_subtype_gives_its_verdict_and_an_unknown_line_is_skipped() {
        let sub = |s: &str, err: bool| match &parse_stream(&format!(r#"{{"type":"result","subtype":"{s}","is_error":{err},"result":"x"}}"#)).unwrap()[0] {
            Event::Final(v) => v.clone(),
            other => panic!("{other:?}"),
        };
        assert!(sub("success", false).ok);
        assert!(!sub("success", true).ok, "is_error wins over the subtype");
        assert!(sub("error_max_turns", true).error.unwrap().contains("turn limit"));
        assert!(sub("error_during_execution", true).error.unwrap().contains("failed while"));
        assert_eq!(parse_stream(r#"{"type":"stream_event","event":{}}"#), Some(vec![Event::Ignored]));
        assert_eq!(parse_stream("not json at all"), None);
    }

    #[test]
    fn a_usage_limit_is_a_failed_result_that_says_so() {
        let ev = events(LIMIT);
        let Some(Event::Final(v)) = ev.last() else { panic!("{ev:?}") };
        assert!(!v.ok && v.limit.as_deref().is_some_and(|l| l.contains("usage limit")), "{v:?}");
    }
}
