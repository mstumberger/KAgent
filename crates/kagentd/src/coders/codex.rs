//! Codex (`codex`), coders.md section 1.3. Written from `plans/facts-codex-cli.md` (documentation and the repository's source, read
//! 2026-12-04) and from nothing else: `codex` was not installed when this was written, so no flag was compared with its `--help` and
//! no stream was recorded. The adapter is tolerant: an unknown event or field is counted and never an error, a field that is
//! missing is "not reported", a line that is not JSON is plain text. The command is `codex exec --json ... -`, the job on stdin.

use kagent_core::agent::children::{CoderMode, CoderTool};
use serde_json::{json, Value};

use super::adapter::{content_text, reported_count, usage_limit, Adapter, Event, Launch, RunSpec, Verdict};

pub struct Codex;

/// The sandbox a profile gets (coders.md section 1.3): the most restrictive one that still lets `edit` edit the working folder.
pub fn sandbox(spec: &RunSpec) -> &'static str {
    if spec.profile.skip_permissions {
        "danger-full-access"
    } else if spec.profile.mode == CoderMode::Plan {
        "read-only"
    } else {
        "workspace-write"
    }
}

impl Adapter for Codex {
    fn tool(&self) -> CoderTool {
        CoderTool::Codex
    }

    fn command(&self) -> &'static str {
        "codex"
    }

    fn install_link(&self) -> &'static str {
        "https://github.com/openai/codex"
    }

    fn probe_args(&self) -> &'static [&'static str] {
        &["exec", "--help"]
    }

    fn required_options(&self) -> &'static [&'static str] {
        &["--json", "--sandbox", "--ask-for-approval", "--model"]
    }

    fn launch(&self, spec: &RunSpec) -> Launch {
        let mut args: Vec<String> = ["exec", "--json", "--sandbox", sandbox(spec), "--ask-for-approval", "never"].iter().map(|s| s.to_string()).collect();
        if let Some(model) = spec.model() {
            args.extend(["--model".into(), model.into()]);
        }
        // A resume (coders.md section 7.3): `-C <checked folder>`, `--sandbox` and `--ask-for-approval` stand before `resume`, where they
        // override the folder, roots and sandbox the session kept (facts fact 8). A session with extra writable roots never gets here:
        // the facts say no way to clear them, so the index refuses it.
        if let Some(r) = spec.resume {
            args.extend(["-C".into(), r.folder.display().to_string(), "resume".into(), r.id.into()]);
        }
        // `-`: the job is read from stdin, never given on the command line.
        args.push("-".into());
        Launch { args, env: Vec::new() }
    }

    fn parse_line(&self, line: &str) -> Option<Vec<Event>> {
        let v: Value = serde_json::from_str(line.trim()).ok()?;
        let text = |p: &str| v.pointer(p).and_then(Value::as_str).map(str::to_string);
        let mut out = Vec::new();
        match v.get("type").and_then(Value::as_str) {
            Some("thread.started") => out.extend(text("/thread_id").map(Event::Session)),
            Some(kind @ ("item.started" | "item.updated" | "item.completed")) => out = item_events(kind, v.get("item").unwrap_or(&Value::Null)),
            Some("turn.completed") => {
                let usage = v.get("usage");
                let (input, output) = (reported_count(usage.and_then(|u| u.get("input_tokens"))), reported_count(usage.and_then(|u| u.get("output_tokens"))));
                if input.is_some() || output.is_some() {
                    out.push(Event::Tokens { input, output });
                }
                out.push(Event::Turn(None));
                out.push(Event::Final(Verdict { ok: true, ..Default::default() }));
            }
            Some("turn.failed") => {
                let message = text("/error/message").filter(|m| !m.trim().is_empty()).unwrap_or_else(|| "the turn failed".into());
                out.push(Event::Final(Verdict { ok: false, limit: usage_limit(&message), error: Some(message), ..Default::default() }));
            }
            Some("error") => out.push(Event::Error(text("/message").filter(|m| !m.trim().is_empty()).unwrap_or_else(|| "the tool reported an error".into()))),
            _ => {}
        }
        if out.is_empty() {
            out.push(Event::Ignored);
        }
        Some(out)
    }

    fn with_flags(&self, mut args: Vec<String>, extra: Vec<String>) -> Vec<String> {
        let n = args.len();
        // Before `resume <id> -` of a resume, else before `-`: the flags of the profile are flags of `exec`.
        let at = if n >= 3 && args[n - 3] == "resume" && args[n - 1] == "-" { n - 3 } else if args.last().is_some_and(|a| a == "-") { n - 1 } else { n };
        args.splice(at..at, extra);
        args
    }

    /// The words of Codex's own errors (the source's strings) on top of the shared ones: no credits left, a spend limit.
    fn usage_limit(&self, text: &str) -> Option<String> {
        const MORE: [&str; 3] = ["out of credits", "spend cap", "spend limit"];
        let lower = text.to_lowercase();
        usage_limit(text).or_else(|| MORE.iter().any(|p| lower.contains(p)).then(|| kagent_core::agent::children::cut(text.trim(), 300).replace('\n', " ")))
    }
}

fn str_of<'a>(item: &'a Value, key: &str) -> &'a str {
    item.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The events of one `item.*` line. A call that is already known is ignored by the feed, so a completed item always carries both.
fn item_events(kind: &str, item: &Value) -> Vec<Event> {
    let (done, id) = (kind == "item.completed", str_of(item, "id").to_string());
    let call = |id: String, name: String, input: Value| Event::Call { id, name, input };
    let failed = matches!(str_of(item, "status"), "failed" | "declined");
    match str_of(item, "type") {
        "agent_message" if done => match str_of(item, "text") {
            "" => Vec::new(),
            text => vec![Event::Text(text.to_string())],
        },
        "command_execution" if kind != "item.updated" => {
            let mut out = vec![call(id.clone(), "command_execution".into(), json!({"command": str_of(item, "command")}))];
            if done {
                let nonzero = item.get("exit_code").and_then(Value::as_i64).is_some_and(|c| c != 0);
                out.push(Event::Result { id, text: str_of(item, "aggregated_output").to_string(), is_error: failed || nonzero });
            }
            out
        }
        "file_change" if done => {
            let mut out = Vec::new();
            for (i, change) in item.get("changes").and_then(Value::as_array).into_iter().flatten().enumerate() {
                let path = str_of(change, "path");
                if path.is_empty() {
                    continue;
                }
                let kind = str_of(change, "kind");
                let id = format!("{id}#{i}");
                out.push(call(id.clone(), "file_change".into(), json!({"path": path, "kind": kind})));
                out.push(Event::Result { id, text: format!("{} {path}", if kind.is_empty() { "changed" } else { kind }), is_error: failed });
            }
            out
        }
        "mcp_tool_call" if kind != "item.updated" => {
            let name = format!("mcp {}/{}", str_of(item, "server"), str_of(item, "tool"));
            let mut out = vec![call(id.clone(), name, item.get("arguments").cloned().unwrap_or(Value::Null))];
            if done {
                let error = item.get("error").filter(|e| !e.is_null());
                let text = match error {
                    Some(e) => e.get("message").and_then(Value::as_str).map_or_else(|| content_text(e), str::to_string),
                    None => item.get("result").map_or_else(String::new, |r| content_text(r.get("content").unwrap_or(r))),
                };
                out.push(Event::Result { id, text, is_error: failed || error.is_some() });
            }
            out
        }
        "web_search" if done => vec![call(id.clone(), "web_search".into(), json!({"query": str_of(item, "query")})), Event::Result { id, text: "searched".into(), is_error: false }],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::agent::children::CoderProfile;

    // Every fixture below is written from `plans/facts-codex-cli.md`, not recorded from a run: the event names are from the
    // documentation, the fields from the repository's source (`exec_events.rs`). "from source, not recorded".
    const NORMAL: &str = include_str!("fixtures/codex-normal.jsonl");
    const WORK: &str = include_str!("fixtures/codex-work.jsonl");
    const ODD: &str = include_str!("fixtures/codex-odd.jsonl");

    fn launch(mode: CoderMode, skip: bool, model: Option<&str>) -> Launch {
        let p = CoderProfile { name: "x".into(), description: String::new(), tool: CoderTool::Codex, mode, model: String::new(), skip_permissions: skip };
        Codex.launch(&RunSpec { profile: &p, model, run_id: "r", deny: &[], mcp_config: None, resume: None })
    }

    fn events(stream: &str) -> Vec<Event> {
        stream.lines().flat_map(|l| Codex.parse_line(l).unwrap_or_default()).collect()
    }

    #[test]
    fn the_command_is_exec_json_with_the_sandbox_of_the_mode_and_the_job_from_stdin() {
        let plan = launch(CoderMode::Plan, false, None).args;
        assert_eq!(plan, ["exec", "--json", "--sandbox", "read-only", "--ask-for-approval", "never", "-"]);
        let edit = launch(CoderMode::Edit, false, Some("gpt-5")).args;
        assert_eq!(edit, ["exec", "--json", "--sandbox", "workspace-write", "--ask-for-approval", "never", "--model", "gpt-5", "-"]);
        for needed in Codex.required_options() {
            assert!(edit.iter().any(|a| a == needed), "{needed} is probed and passed");
        }
        assert_eq!(Codex.probe_args(), ["exec", "--help"]);
        // The only way to the full-access sandbox is a profile of the owner marked so; never a bypass flag.
        let full = launch(CoderMode::Edit, true, None).args;
        assert!(full.windows(2).any(|w| w == ["--sandbox", "danger-full-access"]));
        for args in [&plan, &edit, &full] {
            assert!(args.iter().all(|a| !a.contains("yolo") && !a.contains("bypass") && !a.contains("dangerously") && a != "--full-auto" && a != "--approve-for-me"), "{args:?}");
            assert_eq!(args.last().map(String::as_str), Some("-"), "the job is read from stdin");
        }
        assert!(launch(CoderMode::Plan, false, None).env.is_empty());
    }

    #[test]
    fn a_normal_run_is_a_session_one_message_one_turn_and_the_tokens_it_reported() {
        let ev = events(NORMAL);
        assert_eq!(ev[0], Event::Session("0199a213-81c0-7800-8aa1-bbab2a035a53".into()));
        let texts: Vec<&Event> = ev.iter().filter(|e| matches!(e, Event::Text(_))).collect();
        assert_eq!(texts.len(), 1, "the started message and the reasoning are not stored");
        assert!(ev.contains(&Event::Tokens { input: Some(1200), output: Some(45) }), "cached and reasoning tokens are not added");
        assert!(ev.contains(&Event::Turn(None)));
        assert!(matches!(ev.last(), Some(Event::Final(v)) if v.ok && v.error.is_none() && v.cost.is_none()));
    }

    #[test]
    fn commands_and_file_changes_become_calls_and_results() {
        let ev = events(WORK);
        let calls: Vec<(&str, &str)> = ev.iter().filter_map(|e| if let Event::Call { id, name, .. } = e { Some((id.as_str(), name.as_str())) } else { None }).collect();
        assert!(calls.contains(&("item_1", "command_execution")) && calls.contains(&("item_2#0", "file_change")) && calls.contains(&("item_2#1", "file_change")));
        assert!(calls.iter().any(|(_, n)| *n == "mcp docs/lookup") && calls.iter().any(|(_, n)| *n == "web_search"));
        let result = |id: &str| ev.iter().find_map(|e| if let Event::Result { id: i, text, is_error } = e { (i == id).then(|| (text.clone(), *is_error)) } else { None });
        assert_eq!(result("item_1"), Some(("test result: ok. 2 passed".into(), false)));
        assert_eq!(result("item_3"), Some((String::new(), true)), "declined");
        assert_eq!(result("item_4"), Some((String::new(), true)), "a non-zero exit code");
        assert_eq!(result("item_2#1"), Some(("add /p/app/tests/add.rs".into(), false)));
        assert_eq!(result("item_6"), Some(("found it".into(), false)));
        // The one event of a command that is both started and completed gives the same call twice: the feed takes it once.
        assert_eq!(ev.iter().filter(|e| matches!(e, Event::Call { id, .. } if id == "item_1")).count(), 2);
        assert!(ev.contains(&Event::Tokens { input: Some(5000), output: Some(300) }));
        assert_eq!(super::super::adapter::touched("file_change", &json!({"path": "/p/a.rs", "kind": "delete"})), Some(("/p/a.rs".into(), true)));
    }

    #[test]
    fn what_it_does_not_know_is_ignored_and_what_it_does_not_report_is_not_reported() {
        let lines: Vec<&str> = ODD.lines().collect();
        let parsed: Vec<Option<Vec<Event>>> = lines.iter().map(|l| Codex.parse_line(l)).collect();
        assert_eq!(parsed[2], None, "a line that is not JSON is plain text for the log");
        for i in [0usize, 1, 3, 4, 5, 6] {
            let ev = parsed[i].as_ref().unwrap();
            assert!(ev == &[Event::Ignored] || matches!(ev.as_slice(), [Event::Session(_)]), "line {i}: {ev:?}");
        }
        let all = events(ODD);
        assert!(all.iter().any(|e| matches!(e, Event::Text(t) if t.starts_with("Done, with unknown parts"))));
        assert_eq!(all.iter().filter(|e| matches!(e, Event::Call { name, .. } if name == "file_change")).count(), 1, "a change without a path is skipped, one with is kept");
        assert!(!all.iter().any(|e| matches!(e, Event::Tokens { .. })), "no usage: not reported, never 0");
        assert!(matches!(all.last(), Some(Event::Final(v)) if v.ok && v.input_tokens.is_none() && v.output_tokens.is_none()));
        // A token count that is not a whole number is passed on as refused, not as a number.
        let bad = Codex.parse_line(r#"{"type":"turn.completed","usage":{"input_tokens":-5,"output_tokens":"many"}}"#).unwrap();
        assert!(bad.contains(&Event::Tokens { input: Some(u64::MAX), output: Some(u64::MAX) }));
    }

    #[test]
    fn a_failed_turn_and_an_error_carry_their_message_and_a_limit_is_named() {
        let failed = Codex.parse_line(r#"{"type":"turn.failed","error":{"message":"You’ve hit your usage limit. Try again later."}}"#).unwrap();
        assert!(matches!(&failed[..], [Event::Final(v)] if !v.ok && v.limit.as_deref().is_some_and(|l| l.contains("usage limit")) && v.error.as_deref().is_some_and(|e| e.contains("Try again later"))));
        let plain = Codex.parse_line(r#"{"type":"turn.failed","error":{"message":"stream disconnected"}}"#).unwrap();
        assert!(matches!(&plain[..], [Event::Final(v)] if !v.ok && v.limit.is_none()));
        assert!(matches!(&Codex.parse_line(r#"{"type":"turn.failed"}"#).unwrap()[..], [Event::Final(v)] if v.error.as_deref() == Some("the turn failed")));
        assert_eq!(Codex.parse_line(r#"{"type":"error","message":"boom"}"#).unwrap(), [Event::Error("boom".into())]);
        for said in ["Your workspace is out of credits. Add credits", "You hit your spend cap set by your admin", "Your API key has reached its spend limit.", "rate limit exceeded: slow down", "Quota exceeded. Check your plan and billing details."] {
            assert!(Codex.usage_limit(said).is_some(), "{said}");
        }
        assert!(Codex.usage_limit("Selected model is at capacity. Please try a different model.").is_none(), "capacity is not a usage limit");
        assert!(Codex.usage_limit("everything compiled").is_none());
    }
}
