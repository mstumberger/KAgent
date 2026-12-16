//! `coder_run {resume}` (coders.md sections 7.3 and 11, S37; scenario S37 item 2): through the tool, on a fake `claude` and `codex` on a
//! temporary path and conversations written from documentation, not recorded. No real tool is started. Part of `tests.rs`.

use std::sync::Arc;

use kagent_core::agent::children::ChildStatus;
use kagent_core::tool::{Tool, ToolContext};
use kagent_core::tools::agents::AgentAccess;
use kagent_core::tools::coders::CoderRun;
use serde_json::{json, Value};

use super::super::adapter::Adapter;
use super::super::history::note_made;
use super::super::index::tests::{ID_A, ID_B, ID_C};
use super::super::transcript::tests::CLAUDE;
use super::history::{conversation, history_rig};
use super::*;

/// The fake `claude` for the real adapter: its help, then `body` after it kept its arguments, its folder and its stdin.
pub fn claude_script(r: &Rig, body: &str) {
    let help = super::super::claude::Claude.required_options().join(" ");
    let text = format!(
        "case \"$1\" in --version) echo '2.1.332 (Claude Code)'; exit 0;; --help) echo '{help}'; exit 0;; esac\nOUT={}\necho \"$@\" > $OUT/args\npwd > $OUT/pwd\ncat > $OUT/stdin\n{body}",
        r.dir.path().join("out").display()
    );
    script(r.dir.path(), "fake-coder", &text);
}

/// A rig with the real Claude Code adapter over a script that prints a short stream.
pub async fn resume_rig() -> (Rig, CoderRun) {
    let r = history_rig().await;
    r.coders.register(Arc::new(super::super::claude::Claude));
    claude_script(&r, &format!("echo '{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"{ID_A}\",\"model\":\"m\"}}'\necho '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":1,\"result\":\"went on\"}}'\n"));
    let access = AgentAccess::default();
    access.attach(&r.agent);
    let tool = CoderRun::new(access);
    (r, tool)
}

pub fn ctx(r: &Rig) -> ToolContext {
    let mut ctx = ToolContext::standalone(Duration::from_secs(30), 64 * 1024);
    ctx.session_id = r.parent.clone();
    ctx
}

pub fn call(resume: &str, profile: &str) -> Value {
    json!({"description": "go on", "prompt": "finish the parser", "done_when": "the tests pass", "profile": profile, "resume": resume})
}

/// A folder of its own for a conversation (not the home folder, not KAgent's).
pub fn folder(r: &Rig, name: &str) -> PathBuf {
    let p = r.dir.path().join(name);
    std::fs::create_dir_all(&p).unwrap();
    std::fs::canonicalize(p).unwrap()
}

#[tokio::test]
async fn a_resume_runs_in_the_conversations_folder_with_todays_limits_and_says_so() {
    let (r, tool) = resume_rig().await;
    let app = folder(&r, "app");
    conversation(&r, &app, ID_A, CLAUDE);
    note_made(&r.dir.path().join("data"), ID_A, "child-old", "Fix the build");
    // The card: what it resumes, where (from the lookup before it); KAgent's own conversation asks as a new run.
    tool.prime_with(&call(&ID_A[..8], "claude-edit"), &ctx(&r)).await;
    let a = tool.assess(&call(&ID_A[..8], "claude-edit"));
    assert!(a.summary.ends_with(&format!(" - resumes \"Fix the build\" ({}) in {}", &ID_A[..8], app.display())), "{}", a.summary);
    assert!(a.ask_first && !a.always_ask, "{a:?}");
    assert_eq!(tool.precheck(&call(&ID_A[..8], "claude-edit"), &ctx(&r)).await, None);
    let out = tool.call(call(&ID_A[..8], "claude-edit"), ctx(&r)).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    let child = serde_json::from_str::<Value>(&out.content).unwrap()["agentId"].as_str().unwrap().to_string();
    r.wait(&child, ChildStatus::Done).await;
    let args = std::fs::read_to_string(r.out("args")).unwrap();
    assert!(args.contains(&format!("--resume {ID_A}")) && !args.contains("--session-id"), "the old conversation in place of the run's own id: {args}");
    for today in ["--permission-mode acceptEdits", "--permission-prompts none", "--settings", "--allowedTools"] {
        assert!(args.contains(today), "today's limit {today} is passed again: {args}");
    }
    assert!(!args.contains("finish the parser") && !args.contains("dangerously"), "{args}");
    assert_eq!(std::fs::read_to_string(r.out("pwd")).unwrap().trim(), app.display().to_string(), "the same folder");
    let coder = r.agent.store().meta(&child).await.unwrap().coder.unwrap();
    assert_eq!((coder.resume.as_deref(), coder.session_id.as_deref(), coder.project.as_str()), (Some(ID_A), Some(ID_A), app.to_str().unwrap()));
    let (_, end, _) = r.agent.child_of(&r.parent, &child).unwrap();
    assert!(end.unwrap().detail.ends_with(&format!(", resume {ID_A}")), "the report names the conversation");
}

#[tokio::test]
async fn a_conversation_kagent_did_not_start_always_asks_and_an_unknown_id_asks_with_a_high_risk() {
    let (r, tool) = resume_rig().await;
    conversation(&r, &folder(&r, "app"), ID_A, CLAUDE);
    tool.prime_with(&call(ID_A, "claude-plan"), &ctx(&r)).await;
    let a = tool.assess(&call(ID_A, "claude-plan"));
    assert!(a.always_ask && a.full_asks && a.summary.contains("continues a copy of \"Build failure\""), "the owner chooses it on the card: {a:?}");
    tool.prime_with(&call("ffffffff", "claude-plan"), &ctx(&r)).await;
    let unknown = tool.assess(&call("ffffffff", "claude-plan"));
    assert!(unknown.always_ask && unknown.full_asks && unknown.risk == kagent_core::tool::Risk::High && unknown.summary.ends_with(" - resumes ffffffff in folder unknown"), "{unknown:?}");
    let bad = tool.assess(&call("x; rm -rf /", "claude-plan"));
    assert!(bad.summary.ends_with("an id that is not valid in folder unknown") && !bad.summary.contains("rm -rf"), "{}", bad.summary);
}

#[tokio::test]
async fn a_resume_is_refused_with_a_plain_reason_before_anything_starts() {
    let (r, tool) = resume_rig().await;
    let (app, other) = (folder(&r, "app"), folder(&r, "other"));
    conversation(&r, &app, ID_A, CLAUDE);
    conversation(&r, &app, "0199a213-ffff-7800-8aa1-bbab2a035a53", CLAUDE);
    conversation(&r, &r.dir.path().join("gone"), ID_B, CLAUDE);
    let live = conversation(&r, &app, ID_C, CLAUDE);
    std::fs::File::options().write(true).open(&live).unwrap().set_times(std::fs::FileTimes::new().set_modified(std::time::SystemTime::now())).unwrap();
    let pre = |input: Value| {
        let (tool, ctx) = (&tool, ctx(&r));
        async move { tool.precheck(&input, &ctx).await.unwrap_or_default() }
    };
    assert!(pre(call("0199a213", "claude-edit")).await.contains("more than one"), "a prefix of two");
    assert!(pre(call("--resume", "claude-edit")).await.contains("UUID"), "not an id");
    assert!(pre(call(ID_A, "codex-edit")).await.contains("Claude Code's: use a claude-plan or claude-edit profile"), "another tool");
    assert!(pre(call(ID_B, "claude-edit")).await.starts_with("its folder is gone"));
    assert!(pre(call(ID_C, "claude-edit")).await.starts_with("in use"), "written a moment ago in a terminal");
    let mut elsewhere = call(ID_A, "claude-edit");
    elsewhere["project"] = json!(other.display().to_string());
    assert!(pre(elsewhere.clone()).await.starts_with("a resume works in the folder of its conversation"), "another folder");
    let out = tool.call(elsewhere, ctx(&r)).await.unwrap();
    assert!(out.is_error && !r.out("args").exists(), "the call refuses too, and nothing started: {}", out.content);
    // A conversation a run of KAgent uses now.
    claude_script(&r, "while [ ! -f $OUT/go ]; do sleep 0.05; done\necho '{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"x\"}'\n");
    tool.prime_with(&call(ID_A, "claude-edit"), &ctx(&r)).await;
    let first = tool.call(call(ID_A, "claude-edit"), ctx(&r)).await.unwrap();
    let child = serde_json::from_str::<Value>(&first.content).unwrap()["agentId"].as_str().unwrap().to_string();
    assert!(pre(call(ID_A, "claude-edit")).await.starts_with("already running"));
    let again = tool.call(call(ID_A, "claude-edit"), ctx(&r)).await.unwrap();
    assert!(again.is_error && again.content.starts_with("already running"), "{}", again.content);
    std::fs::write(r.out("go"), "").unwrap();
    r.wait(&child, ChildStatus::Done).await;
}

#[test]
fn a_codex_resume_puts_todays_sandbox_and_the_profiles_flags_before_resume() {
    let codex = super::super::codex::Codex;
    let p = CoderProfile { name: "codex-plan".into(), description: String::new(), tool: CoderTool::Codex, mode: CoderMode::Plan, model: String::new(), skip_permissions: false };
    let resume = super::super::adapter::ResumeSpec { id: ID_C, folder: Path::new("/work/api"), fork: false };
    let spec = super::super::adapter::RunSpec { profile: &p, model: None, run_id: "r", deny: &[], mcp_config: None, resume: Some(resume) };
    let args = codex.launch(&spec).args;
    // The checked folder and today's sandbox before `resume`: the old folder and roots do not come back (facts fact 8).
    assert_eq!(args.join(" "), format!("exec --json --sandbox read-only --ask-for-approval never -C /work/api resume {ID_C} -"));
    let args = codex.with_flags(args, vec!["--ephemeral".into()]);
    assert_eq!(args.join(" "), format!("exec --json --sandbox read-only --ask-for-approval never -C /work/api --ephemeral resume {ID_C} -"));
}

#[tokio::test]
async fn the_command_never_takes_an_id_that_is_not_a_uuid() {
    let r = history_rig().await;
    let p = profile();
    for bad in ["--dangerously-skip-permissions", "0199a213", "0199a213-81c0-7800-8aa1-bbab2a035a53 x"] {
        let spec = super::super::adapter::ResumeSpec { id: bad, folder: Path::new("/tmp"), fork: false };
        assert!(super::super::runner::prepare_wrapped(&r.coders, &p, None, "run", None, Some(spec), |a| a).is_err(), "{bad}");
    }
    let spec = super::super::adapter::ResumeSpec { id: ID_A, folder: Path::new("/tmp"), fork: false };
    let (argv, _, _) = super::super::runner::prepare_wrapped(&r.coders, &p, None, "run", None, Some(spec), |a| a).unwrap();
    assert!(argv.ends_with(&["resume".to_string(), ID_A.to_string()]), "one argument each, no shell: {argv:?}");
}
