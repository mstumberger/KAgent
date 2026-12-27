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
        if spec.profile.mode == CoderMode::Research {
            return research_launch(spec);
        }
        // A resume names the old conversation in place of the run's own id (coders.md section 7.3); every flag after it is today's.
        let (flag, id) = match spec.resume {
            Some(r) => ("--resume", r.id),
            None => ("--session-id", spec.run_id),
        };
        let mut args: Vec<String> = ["-p", "--output-format", "stream-json", "--verbose", flag, id].iter().map(|s| s.to_string()).collect();
        // A conversation KAgent did not start is continued as a copy under a new id (the facts: `--fork-session`); the original is unchanged.
        if spec.resume.is_some_and(|r| r.fork) {
            args.push("--fork-session".into());
        }
        // `plan` and `edit` pass `--permission-prompts none`: what would prompt is denied, nobody can be asked (coders.md section 3).
        let mode = if spec.profile.mode == CoderMode::Plan { "plan" } else { "acceptEdits" };
        args.extend(["--permission-mode".into(), mode.into(), "--permission-prompts".into(), "none".into()]);
        args.extend(["--settings".into(), settings_json(spec.deny)]);
        if spec.profile.mode == CoderMode::Edit {
            args.push("--allowedTools".into());
            args.push(EDIT_COMMANDS.iter().map(|c| format!("Bash({c}:*)")).chain(["Bash(git status)".to_string()]).collect::<Vec<_>>().join(","));
        }
        // A resume restores the conversation's model (the facts): today's profile names it every time, `default` when it names none.
        match spec.model() {
            Some(model) => args.extend(["--model".into(), model.into()]),
            None if spec.resume.is_some() => args.extend(["--model".into(), "default".into()]),
            None => {}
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

/// A research run (coders.md section 14.2, the facts file's section 6): no built-in tool, no setting of the owner's, none of his MCP
/// servers; only KAgent's server, of which only the four reading tools may run and the four writing ones are out of Claude's context.
/// Plan mode is never used (it runs commands). No flag of an owner's profile is ever added. The token is in no argument.
fn research_launch(spec: &RunSpec) -> Launch {
    let mcp = spec.mcp_config.map(|p| p.display().to_string()).unwrap_or_default();
    let mut args: Vec<String> = ["-p", "--output-format", "stream-json", "--verbose", "--session-id", spec.run_id, "--no-session-persistence", "--restricted", "--tools", "", "--strict-mcp-config", "--mcp-config"].iter().map(|s| s.to_string()).collect();
    args.push(mcp);
    args.extend(["--permission-mode", "dontAsk", "--permission-prompts", "none", "--allowedTools"].map(String::from));
    args.push(super::research::ALLOWED.join(","));
    args.push("--disallowedTools".into());
    args.push(super::research::DISALLOWED.join(","));
    args.extend(["--settings".into(), settings_json(spec.deny)]);
    if let Some(model) = spec.model() {
        args.extend(["--model".into(), model.into()]);
    }
    // A call that takes longer than two minutes is waited for, never moved to a background task (facts file section 4).
    Launch { args, env: vec![("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS".into(), "0".into())] }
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
            // The model of the run's own answers (from documentation, not recorded): a replaced model shows here. A subagent of the
            // tool has its own model, so its lines (`parent_tool_use_id`) do not count.
            if v.get("parent_tool_use_id").is_none_or(Value::is_null) {
                if let Some(model) = v.pointer("/message/model").and_then(Value::as_str) {
                    out.push(Event::Model(model.to_string()));
                }
            }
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
        // The SDK's rate limit event (from documentation, not recorded; the print-mode line is not documented): a rejected one is the limit.
        Some("rate_limit_event") => {
            let info = v.get("rate_limit_info").unwrap_or(&v);
            let field = |a: &str, b: &str| info.get(a).or_else(|| info.get(b)).cloned().unwrap_or(Value::Null);
            if field("status", "status").as_str() == Some("rejected") {
                let kind = field("rate_limit_type", "rateLimitType").as_str().unwrap_or("usage").replace('_', " ");
                let resets = field("resets_at", "resetsAt").as_i64().and_then(|t| chrono::DateTime::from_timestamp(t, 0)).map(|t| t.with_timezone(&chrono::Local).format("%a %H:%M").to_string());
                out.push(Event::Error(match resets {
                    Some(at) => format!("You've hit your {kind} limit · resets {at}"),
                    None => format!("You've hit your {kind} limit"),
                }));
            }
        }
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
        Claude.launch(&RunSpec { profile: &p, model, run_id: "11111111-2222-3333-4444-555555555555", deny: &deny, mcp_config: None, resume: None }).args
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
    fn a_research_run_has_the_fixed_command_of_the_facts_file_and_no_token() {
        let p = profile(CoderMode::Research, false);
        let deny = [PathBuf::from("/home/o/.config/kagent"), PathBuf::from("/home/o/.local/share/kagent")];
        let mcp = PathBuf::from("/run/user/1000/kagent/research/r1/mcp.json");
        let l = Claude.launch(&RunSpec { profile: &p, model: Some("sonnet"), run_id: "r1", deny: &deny, mcp_config: Some(&mcp), resume: None });
        let at = |flag: &str| l.args[l.args.iter().position(|a| a == flag).unwrap_or_else(|| panic!("{flag} in {:?}", l.args)) + 1].clone();
        assert_eq!(&l.args[..10], ["-p", "--output-format", "stream-json", "--verbose", "--session-id", "r1", "--no-session-persistence", "--restricted", "--tools", ""]);
        assert!(l.args.contains(&"--strict-mcp-config".to_string()));
        assert_eq!((at("--mcp-config"), at("--permission-mode"), at("--permission-prompts"), at("--model")), (mcp.display().to_string(), "dontAsk".into(), "none".into(), "sonnet".into()));
        assert_eq!(at("--allowedTools"), "mcp__kagent__kagent_status,mcp__kagent__kagent_diagnose,mcp__kagent__kagent_tools,mcp__kagent__kagent_call");
        assert_eq!(at("--disallowedTools"), "mcp__kagent__kagent_propose,mcp__kagent__kagent_apply,mcp__kagent__kagent_undo,mcp__kagent__kagent_changes");
        assert!(at("--settings").contains("Read(//home/o/.config/kagent/**)"));
        for never in ["plan", "acceptEdits", "--bare", "--dangerously-skip-permissions", "bypassPermissions", "Bash"] {
            assert!(!l.args.iter().any(|a| a == never || a.starts_with(&format!("{never}("))), "{never} in {:?}", l.args);
        }
        assert_eq!(l.env, vec![("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS".to_string(), "0".to_string())]);
    }

    #[test]
    fn a_rejected_rate_limit_event_says_the_limit_and_its_reset() {
        // From the Agent SDK's RateLimitEvent (documentation, not recorded): the print-mode line is not documented.
        let ev = parse_stream(r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resets_at":1765900000,"rate_limit_type":"five_hour"}}"#).unwrap();
        let Event::Error(text) = &ev[0] else { panic!("{ev:?}") };
        assert!(text.starts_with("You've hit your five hour limit · resets ") && usage_limit(text).is_some(), "{text}");
        assert_eq!(parse_stream(r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning"}}"#), Some(vec![Event::Ignored]), "a warning is not the limit");
    }

    #[test]
    fn a_usage_limit_is_a_failed_result_that_says_so() {
        let ev = events(LIMIT);
        let Some(Event::Final(v)) = ev.last() else { panic!("{ev:?}") };
        assert!(!v.ok && v.limit.as_deref().is_some_and(|l| l.contains("usage limit")), "{v:?}");
    }
}
