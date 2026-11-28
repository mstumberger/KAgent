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
    assert_eq!(end.detail, "claude claude-sonnet-4-5 in project, 5 turns, $0.12, not done, it needed permission: Bash(cargo publish)");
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
