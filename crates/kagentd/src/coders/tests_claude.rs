//! Claude Code on the runner: a fake `claude` that prints a stream written from the documentation (not recorded), through the
//! real adapter. Part of `tests.rs`.

use std::sync::Arc;

use kagent_core::agent::children::ChildStatus;

use super::super::adapter::Adapter;

use super::*;

const EDIT: &str = include_str!("fixtures/claude-edit.jsonl");
const LIMIT: &str = include_str!("fixtures/claude-limit.jsonl");

fn claude_profile() -> CoderProfile {
    CoderProfile { name: "claude-edit".into(), description: String::new(), tool: CoderTool::Claude, mode: CoderMode::Edit, model: String::new(), skip_permissions: false }
}

/// A rig whose `claude` is the real adapter over a script that prints `stream`.
async fn claude_rig(stream: &str) -> Rig {
    let r = rig().await;
    r.coders.register(Arc::new(super::super::claude::Claude));
    let help = super::super::claude::Claude.required_options().join(" ");
    let text = format!(
        "case \"$1\" in --version) echo '2.1.332 (Claude Code)'; exit 0;; --help) echo '{help}'; exit 0;; esac\nOUT={}\necho \"$@\" > $OUT/args\ncat > $OUT/stdin\ncat <<'STREAM'\n{}\nSTREAM\n",
        r.dir.path().join("out").display(),
        stream.trim_end()
    );
    script(r.dir.path(), "fake-coder", &text);
    r
}

#[tokio::test]
async fn a_claude_run_ends_with_the_report_the_denials_and_the_transcript_of_its_stream() {
    let r = claude_rig(EDIT).await;
    let child = r.agent.start_coder(CoderRequest { profile: claude_profile(), ..r.request("job-claude") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    let (view, end, _) = r.agent.child_of(&r.parent, &child.id).unwrap();
    let end = end.unwrap();
    // From S37 the line ends with the tool's conversation id, so the run can be resumed (coders.md section 7.3).
    assert_eq!(end.detail, "claude claude-sonnet-4-5 in project, 5 turns, $0.12, not done, it needed permission: Bash(cargo publish), resume 11111111-2222-3333-4444-555555555555");
    assert!(end.output.starts_with("Added the test and it passes"), "{}", end.output);
    assert_eq!(view.files.iter().map(|f| (f.path.as_str(), f.changed)).collect::<Vec<_>>(), [("/p/app/src/lib.rs", true)]);
    let m = r.messages(&child.id).await;
    assert!(m.iter().any(|x| x.role == Role::Assistant && x.content == "I will look at the test module first."));
    assert!(m.iter().any(|x| x.role == Role::Tool && x.is_error && x.content.contains("denied")), "a refused call is a tool message with is_error");
    assert_eq!(r.agent.store().meta(&child.id).await.unwrap().coder.unwrap().session_id.as_deref(), Some("11111111-2222-3333-4444-555555555555"));
    // The command: the profile's flags, the run id as the tool's session, no flag that skips its checks; the job on stdin.
    let args = std::fs::read_to_string(r.out("args")).unwrap();
    assert!(args.contains("-p --output-format stream-json --verbose --session-id ") && args.contains(&child.id) && args.contains("--permission-mode acceptEdits --permission-prompts none"), "{args}");
    assert!(!args.contains("dangerously") && !args.contains("Your job"), "{args}");
    assert!(std::fs::read_to_string(r.out("stdin")).unwrap().contains("Your job:\ndo the job"));
    // The folders of KAgent are denied to its file tools in the settings of the run.
    assert!(args.contains(&format!("Read(/{}/**)", r.dir.path().join("config").display())), "{args}");
}

#[tokio::test]
async fn a_claude_usage_limit_fails_the_run_with_that_reason_and_a_stream_without_a_result_fails_too() {
    let r = claude_rig(LIMIT).await;
    let child = r.agent.start_coder(CoderRequest { profile: claude_profile(), ..r.request("job-limit") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Failed).await;
    let error = r.agent.child_of(&r.parent, &child.id).unwrap().1.unwrap().error.unwrap();
    assert!(error.starts_with("usage limit reached: Claude AI usage limit reached"), "{error}");

    let r = claude_rig(EDIT.lines().take(3).collect::<Vec<_>>().join("\n").as_str()).await;
    let child = r.agent.start_coder(CoderRequest { profile: claude_profile(), ..r.request("job-cut") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Failed).await;
    assert_eq!(r.agent.child_of(&r.parent, &child.id).unwrap().1.unwrap().error.as_deref(), Some("the tool ended without a result"));
}

/// What the tap of the workflow engine hears from a run: the numbers of the tool's own stream.
fn listen(r: &Rig) -> Arc<std::sync::Mutex<Vec<kagent_core::workflow::usage::Reported>>> {
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = log.clone();
    r.agent.set_usage_tap(Arc::new(move |_, reported| sink.lock().unwrap().push(reported)));
    log
}

#[tokio::test]
async fn what_the_result_line_says_about_usage_is_passed_on_and_a_stream_without_counts_says_nothing() {
    // From documentation, not recorded: the `usage` object of the result line.
    let with = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":4,"result":"done","total_cost_usd":0.25,"usage":{"input_tokens":900,"output_tokens":120,"cache_read_input_tokens":5000}}"#;
    let r = claude_rig(with).await;
    let heard = listen(&r);
    let child = r.agent.start_coder(CoderRequest { profile: claude_profile(), ..r.request("job-usage") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    // (The parent's own turn after the notice is heard too: it is the one with a model.)
    let said: Vec<_> = heard.lock().unwrap().iter().filter(|x| x.model.as_deref().is_none_or(|m| !m.contains("::"))).cloned().collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!((said[0].requests, said[0].input_tokens, said[0].output_tokens, said[0].cost), (Some(4), Some(900), Some(120), Some(0.25)), "cached input is not added");

    // The recorded-style fixture has no `usage` object: turns and cost are there, tokens are not reported.
    let r = claude_rig(EDIT).await;
    let heard = listen(&r);
    let child = r.agent.start_coder(CoderRequest { profile: claude_profile(), ..r.request("job-nousage") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    let said: Vec<_> = heard.lock().unwrap().iter().filter(|x| x.model.as_deref().is_none_or(|m| !m.contains("::"))).cloned().collect();
    assert_eq!(said[0].model.as_deref(), Some("claude-sonnet-4-5"), "the init line's model goes with the report");
    assert_eq!((said[0].requests, said[0].input_tokens, said[0].output_tokens, said[0].cost), (Some(5), None, None, Some(0.1234)));
}

#[tokio::test]
async fn made_up_numbers_in_a_result_line_reach_the_totals_only_to_be_refused() {
    use kagent_core::workflow::usage::Totals;
    let hostile = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":-3,"result":"done","total_cost_usd":-2,"usage":{"input_tokens":-5,"output_tokens":1.5}}"#;
    let r = claude_rig(hostile).await;
    let heard = listen(&r);
    let child = r.agent.start_coder(CoderRequest { profile: claude_profile(), ..r.request("job-hostile") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    let said: Vec<_> = heard.lock().unwrap().iter().filter(|x| x.model.is_none()).cloned().collect();
    let mut t = Totals::default();
    t.add(&said[0]);
    assert_eq!((t.requests, t.input_tokens, t.output_tokens, t.cost, t.refused), (None, None, None, None, 1), "{said:?}");
    // The report line the owner reads never shows a negative cost.
    let (_, end, _) = r.agent.child_of(&r.parent, &child.id).unwrap();
    assert!(!end.unwrap().detail.contains('-'), "no negative number in the report line");
}

/// routes.md section 12.1: where the process starts, the project's rule is asked again (a rule set after `start_coder` admitted the run).
struct RuleSetMeanwhile(std::sync::atomic::AtomicUsize);

impl kagent_core::agent::project_rules::ProjectRules for RuleSetMeanwhile {
    fn model(&self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn coder(&self, _: &str, profile: &str) -> Option<String> {
        // The first question (`start_coder`) is allowed; from the second on (the process start) the rule refuses.
        (self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0).then(|| format!("not started: project acme allows only local providers; the coding agent {profile} talks to its own provider and the rule does not allow it"))
    }
    fn restricts(&self, _: &str) -> Option<String> {
        None
    }
}

#[tokio::test]
async fn a_coder_process_is_not_started_when_the_rule_refuses_it_where_the_process_starts() {
    let r = claude_rig(EDIT).await;
    r.agent.set_project_rules(Arc::new(RuleSetMeanwhile(Default::default())));
    match r.agent.start_coder(CoderRequest { profile: claude_profile(), ..r.request("job-ruled") }).await {
        Err(e) => assert!(format!("{e:#}").contains("not started: project acme"), "{e:#}"),
        Ok(child) => {
            r.wait(&child.id, ChildStatus::Failed).await;
            let (_, end, _) = r.agent.child_of(&r.parent, &child.id).unwrap();
            assert!(end.unwrap().error.unwrap_or_default().contains("not started: project acme"));
        }
    }
    assert!(!r.dir.path().join("out/args").exists(), "the tool never ran");
}

/// Made-up model names in the shape the real lines have (from documentation, not recorded).
#[tokio::test]
async fn the_model_the_tool_reports_is_kept_and_a_report_without_one_says_so() {
    let replaced = concat!(
        r#"{"type":"system","subtype":"init","model":"made-up-asked"}"#, "\n",
        r#"{"type":"assistant","message":{"model":"made-up-replacement","content":[{"type":"text","text":"hi"}]}}"#, "\n",
        r#"{"type":"assistant","parent_tool_use_id":"toolu_9","message":{"model":"made-up-helper","content":[{"type":"text","text":"sub"}]}}"#, "\n",
        r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"note"}]}}"#, "\n",
        r#"{"type":"result","subtype":"success","is_error":false,"result":"done"}"#,
    );
    for (stream, used, says) in [(replaced, Some("made-up-replacement"), "claude made-up-replacement in "), (r#"{"type":"result","subtype":"success","is_error":false,"result":"done"}"#, None, "claude fable (asked, model not reported) in ")] {
        let r = claude_rig(stream).await;
        let child = r.agent.start_coder(CoderRequest { profile: claude_profile(), model: Some("fable".into()), ..r.request("job-model") }).await.unwrap();
        r.wait(&child.id, ChildStatus::Done).await;
        let (_, end, _) = r.agent.child_of(&r.parent, &child.id).unwrap();
        assert!(end.unwrap().detail.starts_with(says), "{says}");
        let coder = r.agent.store().meta(&child.id).await.unwrap().coder.unwrap();
        assert_eq!((coder.model_asked.as_deref(), coder.model_used.as_deref()), (Some("fable"), used));
    }
}
