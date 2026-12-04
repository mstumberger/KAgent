//! Codex on the runner: a fake `codex` script on a temporary path that prints a stream written from the facts file (documentation
//! and the repository's source, "not recorded"), through the real adapter. No real `codex` is started and nothing needs the
//! network. Part of `tests.rs`.

use kagent_core::agent::children::{ChildStatus, CoderLauncher};

use super::super::adapter::Adapter;
use super::*;

const NORMAL: &str = include_str!("fixtures/codex-normal.jsonl");
const WORK: &str = include_str!("fixtures/codex-work.jsonl");
const LIMIT: &str = include_str!("fixtures/codex-limit.jsonl");
const LIMIT_LATER: &str = include_str!("fixtures/codex-limit-later.jsonl");
const ERROR: &str = include_str!("fixtures/codex-error.jsonl");
const ODD: &str = include_str!("fixtures/codex-odd.jsonl");

fn codex_profile(mode: CoderMode) -> CoderProfile {
    CoderProfile { name: format!("codex-{}", mode.id()), description: String::new(), tool: CoderTool::Codex, mode, model: String::new(), skip_permissions: false }
}

/// A rig whose `codex` is the real adapter over a script: `--version`, the `exec --help` the probe needs, then `body`.
async fn codex_rig(body: &str) -> Rig {
    let r = rig().await;
    let help = super::super::codex::Codex.required_options().join(" ");
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {"codexBinary": r.dir.path().join("fake-coder").display().to_string()}})).unwrap();
    let text = format!(
        "case \"$1\" in --version) echo 'codex-cli 9.9.9'; exit 0;; esac\ncase \"$2\" in --help) echo '{help}'; exit 0;; esac\nOUT={}\necho \"$$\" > $OUT/pid\necho \"$@\" > $OUT/args\nenv > $OUT/env\ncat > $OUT/stdin\n{body}",
        r.dir.path().join("out").display()
    );
    script(r.dir.path(), "fake-coder", &text);
    r
}

fn print_of(stream: &str) -> String {
    format!("cat <<'STREAM'\n{}\nSTREAM\n", stream.trim_end())
}

async fn run(r: &Rig, mode: CoderMode, what: &str, status: ChildStatus) -> (kagent_core::agent::children::ChildView, kagent_core::agent::children::End, String) {
    let child = r.agent.start_coder(CoderRequest { profile: codex_profile(mode), ..r.request(what) }).await.unwrap();
    r.wait(&child.id, status).await;
    let (view, end, _) = r.agent.child_of(&r.parent, &child.id).unwrap();
    (view, end.unwrap(), child.id)
}

#[tokio::test]
async fn a_normal_run_reports_the_final_message_the_usage_and_keeps_the_thread_id() {
    let r = codex_rig(&print_of(NORMAL)).await;
    let (_, end, id) = run(&r, CoderMode::Plan, "job-normal", ChildStatus::Done).await;
    assert_eq!(end.output, "The function add(a, b) already returns the sum. Nothing needs to change.");
    assert!(end.detail.starts_with("codex ") && end.detail.contains("1 turn"), "{}", end.detail);
    assert!(!end.detail.contains('$'), "no cost is reported by this stream: none is shown");
    assert_eq!(r.agent.store().meta(&id).await.unwrap().coder.unwrap().session_id.as_deref(), Some("0199a213-81c0-7800-8aa1-bbab2a035a53"), "the thread id is kept for S37");
    let args = std::fs::read_to_string(r.out("args")).unwrap();
    assert_eq!(args.trim(), "exec --json --sandbox read-only --ask-for-approval never -");
    assert!(std::fs::read_to_string(r.out("stdin")).unwrap().contains("Your job:\ndo the job"), "the job is on stdin and not in the arguments");
    assert!(!args.contains("Your job") && !args.contains("dangerously") && !args.contains("bypass"));
    let env = std::fs::read_to_string(r.out("env")).unwrap_or_default();
    assert!(!env.contains("KAGENT") && !env.contains("OPENAI_API_KEY") && !env.contains("CODEX_HOME"), "no credential variable reaches it");
}

#[tokio::test]
async fn a_run_with_commands_and_file_changes_fills_the_card_and_the_transcript() {
    let r = codex_rig(&print_of(WORK)).await;
    let (view, end, id) = run(&r, CoderMode::Edit, "job-work", ChildStatus::Done).await;
    assert!(end.output.starts_with("Added tests/add.rs and ran cargo test"), "{}", end.output);
    assert_eq!(view.files.iter().map(|f| (f.path.as_str(), f.changed)).collect::<Vec<_>>(), [("/p/app/src/lib.rs", true), ("/p/app/tests/add.rs", true)]);
    assert!(std::fs::read_to_string(r.out("args")).unwrap().contains("--sandbox workspace-write"));
    let m = r.messages(&id).await;
    let calls = m.iter().flat_map(|x| x.tool_calls.iter()).filter(|c| c.name == "command_execution").count();
    assert_eq!(calls, 3, "each command once, though one was printed at its start and again at its end");
    assert!(m.iter().any(|x| x.role == Role::Tool && x.content.contains("2 passed") && !x.is_error));
    assert!(m.iter().any(|x| x.role == Role::Tool && x.is_error), "a declined or failed command is an error result");
}

#[tokio::test]
async fn a_usage_limit_ends_the_run_with_its_words_and_the_reset_when_the_message_has_one() {
    let r = codex_rig(&print_of(LIMIT)).await;
    let (_, end, _) = run(&r, CoderMode::Edit, "job-limit", ChildStatus::Failed).await;
    let error = end.error.unwrap();
    assert!(error.starts_with("usage limit reached: ") && error.contains("hit your usage limit"), "{error}");
    let now = chrono::Utc::now();
    let hit = kagent_core::workflow::limit::from_coder_error(&error, now).expect("a coder's limit");
    assert!(hit.until.is_some_and(|t| t > now), "\"Try again at 11:59 PM.\" is a reset time the shared reader understands (the format is an assumption: not verified)");
    let r = codex_rig(&print_of(LIMIT_LATER)).await;
    let (_, end, _) = run(&r, CoderMode::Edit, "job-later", ChildStatus::Failed).await;
    let hit = kagent_core::workflow::limit::from_coder_error(&end.error.unwrap(), now).unwrap();
    assert_eq!(hit.until, None, "no reset time known");
}

#[tokio::test]
async fn an_error_without_a_completed_turn_fails_the_run_with_the_message_and_the_partial_text() {
    let r = codex_rig(&print_of(ERROR)).await;
    let (_, end, _) = run(&r, CoderMode::Edit, "job-error", ChildStatus::Failed).await;
    assert_eq!(end.error.as_deref(), Some("stream disconnected before completion"));
    assert_eq!(end.output, "I got as far as the parser.", "what it said before it failed");
}

#[tokio::test]
async fn unknown_events_and_a_broken_line_do_not_stop_the_run() {
    let r = codex_rig(&print_of(ODD)).await;
    let (view, end, _) = run(&r, CoderMode::Edit, "job-odd", ChildStatus::Done).await;
    assert!(end.output.starts_with("Done, with unknown parts"), "{}", end.output);
    assert_eq!(view.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["/p/a.rs"]);
}

#[tokio::test]
async fn a_huge_line_is_dropped_and_the_stream_goes_on_and_a_stream_cut_mid_line_fails_the_run() {
    // 3 MiB on one line, then a good stream: memory stays bounded and the run is judged by what is read.
    let r = codex_rig(&format!("head -c 3145728 /dev/zero | tr '\\0' x\necho\n{}", print_of(NORMAL))).await;
    let (_, end, id) = run(&r, CoderMode::Plan, "job-huge", ChildStatus::Done).await;
    assert!(end.output.starts_with("The function add"), "{}", end.output);
    assert!(r.messages(&id).await.iter().all(|m| m.content.len() < 100_000), "the huge line is stored nowhere");
    // The tool dies in the middle of a line: no verdict, and it says so.
    let r = codex_rig("printf '{\"type\":\"thread.started\",\"thread_id\":\"abc\"}\\n{\"type\":\"item.comp'").await;
    let (_, end, _) = run(&r, CoderMode::Plan, "job-cut", ChildStatus::Failed).await;
    assert_eq!(end.error.as_deref(), Some("the tool ended without a result"));
}

#[tokio::test]
async fn stop_kills_the_process_group_and_reports_nothing() {
    let r = codex_rig(&format!("echo '{}'\nsleep 60 &\nsleep 60", r#"{"type":"item.completed","item":{"id":"i","type":"agent_message","text":"working"}}"#)).await;
    let child = r.agent.start_coder(CoderRequest { profile: codex_profile(CoderMode::Edit), ..r.request("job-stop-codex") }).await.unwrap();
    let end = Instant::now() + Duration::from_secs(10);
    while !r.agent.child_of(&r.parent, &child.id).is_some_and(|(v, _, _)| v.tail == ["working"]) {
        assert!(Instant::now() < end, "the first line arrives");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pid: u32 = std::fs::read_to_string(r.out("pid")).unwrap().trim().parse().unwrap();
    assert_eq!(r.agent.cancel_child(&r.parent, &child.id).await, Ok(ChildStatus::Cancelled));
    let end = Instant::now() + Duration::from_secs(10);
    while kagent_core::tools::exec::group_alive(pid) {
        assert!(Instant::now() < end, "the group of the tool is still alive");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(r.notes().await.iter().all(|n| !n.contains("job-stop-codex")));
}

#[tokio::test]
async fn a_version_whose_help_lacks_a_flag_it_is_given_is_not_supported_and_never_started() {
    let r = rig().await;
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {"codexBinary": r.dir.path().join("fake-coder").display().to_string()}})).unwrap();
    script(r.dir.path(), "fake-coder", &format!("case \"$1\" in --version) echo 'codex-cli 0.1'; exit 0;; esac\ncase \"$2\" in --help) echo '--json --sandbox --model'; exit 0;; esac\ntouch {}/started", r.dir.path().join("out").display()));
    let why = r.coders.admit(&codex_profile(CoderMode::Edit)).unwrap_err();
    assert!(why.contains("not supported") && why.contains("--ask-for-approval"), "{why}");
    assert!(!r.out("started").exists());
}
