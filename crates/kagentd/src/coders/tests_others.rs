//! Antigravity and OpenCode on the same runner, through their real adapters over a fake command (streams written from the
//! documentation and `--help`, never recorded; no real tool is started). Part of `tests.rs`.

use std::sync::Arc;

use kagent_core::agent::children::{ChildStatus, CoderLauncher};

use super::super::adapter::Adapter;
use super::*;

fn profile_of(tool: CoderTool, mode: CoderMode) -> CoderProfile {
    CoderProfile { name: format!("{}-{}", tool.id(), mode.id()), description: String::new(), tool, mode, model: String::new(), skip_permissions: false }
}

/// A rig whose command for `tool` is a script that prints `version`, the help of the adapter and then `body`.
async fn tool_rig(tool: CoderTool, adapter: Arc<dyn Adapter>, help: &str, body: &str) -> Rig {
    let r = rig().await;
    let key = match tool {
        CoderTool::Agy => "agyBinary",
        CoderTool::Opencode => "opencodeBinary",
        CoderTool::Claude => "claudeBinary",
        CoderTool::Codex => "codexBinary",
    };
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {key: r.dir.path().join("fake-coder").display().to_string()}})).unwrap();
    r.coders.register(adapter);
    let text = format!("case \"$1\" in --version) echo '1.0.0'; exit 0;; --help|help) echo '{help}'; exit 0;; esac\ncase \"$2\" in --help) echo '{help}'; exit 0;; esac\nOUT={}\necho \"$@\" > $OUT/args\nenv > $OUT/env\ncat > $OUT/stdin\n{body}", r.dir.path().join("out").display());
    script(r.dir.path(), "fake-coder", &text);
    r
}

fn print_of(file: &str) -> String {
    format!("cat <<'STREAM'\n{}\nSTREAM\n", file.trim_end())
}

#[tokio::test]
async fn an_antigravity_run_reads_its_stream_and_its_plain_output_is_the_way_out() {
    let agy = super::super::agy::Agy;
    let help = agy.required_options().join(" ");
    let r = tool_rig(CoderTool::Agy, Arc::new(super::super::agy::Agy), &help, &print_of(include_str!("fixtures/agy-print.jsonl"))).await;
    let child = r.agent.start_coder(CoderRequest { profile: profile_of(CoderTool::Agy, CoderMode::Edit), ..r.request("job-agy") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    let (view, end, _) = r.agent.child_of(&r.parent, &child.id).unwrap();
    let end = end.unwrap();
    assert_eq!((end.output.as_str(), end.detail.as_str()), ("Renamed the two files.", "agy gemini-3-pro in project, 2 turns"));
    assert_eq!((view.tool.as_deref(), view.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>()), (Some("agy"), vec!["/p/a.txt"]));
    let args = std::fs::read_to_string(r.out("args")).unwrap();
    assert!(args.starts_with("--print --output-format stream-json --mode accept-edits --settings "), "{args}");
    assert!(std::fs::read_to_string(r.out("stdin")).unwrap().contains("Your job:\ndo the job"), "the job is on stdin, not in the arguments");
    assert!(!args.contains("Your job") && !args.contains("dangerously"));

    // A tool that prints plain text only (the format is not confirmed on this machine): the output is the answer.
    let r = tool_rig(CoderTool::Agy, Arc::new(super::super::agy::Agy), &help, "echo 'Renamed the files, plain.'").await;
    let child = r.agent.start_coder(CoderRequest { profile: profile_of(CoderTool::Agy, CoderMode::Plan), ..r.request("job-plain") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    assert_eq!(r.agent.child_of(&r.parent, &child.id).unwrap().1.unwrap().output, "Renamed the files, plain.");
}

#[tokio::test]
async fn an_opencode_run_has_no_result_line_so_the_last_text_of_a_clean_exit_is_the_answer() {
    let oc = super::super::opencode::OpenCode;
    let help = oc.required_options().join(" ");
    let clean: String = include_str!("fixtures/opencode-run.jsonl").lines().filter(|l| !l.contains("\"type\":\"error\"")).collect::<Vec<_>>().join("\n");
    let r = tool_rig(CoderTool::Opencode, Arc::new(super::super::opencode::OpenCode), &help, &print_of(&clean)).await;
    let child = r.agent.start_coder(CoderRequest { profile: profile_of(CoderTool::Opencode, CoderMode::Edit), ..r.request("job-oc") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    let end = r.agent.child_of(&r.parent, &child.id).unwrap().1.unwrap();
    assert_eq!((end.output.as_str(), end.detail.as_str()), ("Added the test.", "opencode in project, 1 turn, $0.00"));
    let args = std::fs::read_to_string(r.out("args")).unwrap();
    assert!(args.starts_with("run --format json --agent build"), "{args}");
    let env = std::fs::read_to_string(r.out("env")).unwrap();
    assert!(env.contains("OPENCODE_PERMISSION={") && env.contains("\"external_directory\":\"deny\""), "the permissions of the run: {env}");

    // The stream with its error line: the run fails with what the tool said, and a rate limit says so.
    let r = tool_rig(CoderTool::Opencode, Arc::new(super::super::opencode::OpenCode), &help, &print_of(include_str!("fixtures/opencode-run.jsonl"))).await;
    let child = r.agent.start_coder(CoderRequest { profile: profile_of(CoderTool::Opencode, CoderMode::Plan), ..r.request("job-oc-limit") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Failed).await;
    let error = r.agent.child_of(&r.parent, &child.id).unwrap().1.unwrap().error.unwrap();
    assert!(error.starts_with("usage limit reached: Rate limit reached"), "{error}");
}

#[tokio::test]
async fn a_version_whose_help_lacks_an_option_is_not_supported_and_is_never_started() {
    // OpenCode's help without `--format`: the adapter would pass it, so the run does not start.
    let r = tool_rig(CoderTool::Opencode, Arc::new(super::super::opencode::OpenCode), "--model --agent", "echo started > $OUT/started").await;
    let why = r.coders.admit(&profile_of(CoderTool::Opencode, CoderMode::Edit)).unwrap_err();
    assert!(why.contains("not supported") && why.contains("--format") && why.contains("https://opencode.ai"), "{why}");
    let before = r.agent.store().list().await.unwrap().len();
    assert!(r.agent.start_coder(CoderRequest { profile: profile_of(CoderTool::Opencode, CoderMode::Edit), ..r.request("job") }).await.is_err());
    assert_eq!(r.agent.store().list().await.unwrap().len(), before);
    assert!(!r.out("started").exists(), "never a guess run");
    let states = r.coders.tool_states(true);
    assert_eq!(states.iter().map(|s| (s.tool.as_str(), s.state)).collect::<Vec<_>>().len(), 4, "claude, agy, opencode and codex are listed");
    assert_eq!(states.last().unwrap().tool, "codex");
    // OpenCode is not installed here: the page shows that, with its link.
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {"opencodeBinary": r.dir.path().join("none").display().to_string()}})).unwrap();
    let state = r.coders.tool_state(CoderTool::Opencode, true);
    assert_eq!((state.state, state.install_link.as_deref()), (super::super::probe::State::NotInstalled, Some("https://opencode.ai")));
}

#[tokio::test]
async fn the_built_in_profiles_of_every_tool_never_skip_a_tools_checks() {
    let r = rig().await;
    let profiles = r.coders.profiles();
    assert_eq!(profiles.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["claude-plan", "claude-edit", "claude-research", "agy-plan", "agy-edit", "opencode-plan", "opencode-edit", "codex-plan", "codex-edit"]);
    for p in &profiles {
        let adapter: Arc<dyn Adapter> = match p.tool {
            CoderTool::Claude => Arc::new(super::super::claude::Claude),
            CoderTool::Agy => Arc::new(super::super::agy::Agy),
            CoderTool::Opencode => Arc::new(super::super::opencode::OpenCode),
            CoderTool::Codex => Arc::new(super::super::codex::Codex),
        };
        let launch = adapter.launch(&super::super::adapter::RunSpec { profile: p, model: None, run_id: "r", deny: &[], mcp_config: None, resume: None });
        let all = launch.args.iter().chain(launch.env.iter().map(|(_, v)| v)).cloned().collect::<Vec<_>>().join(" ");
        for bad in ["dangerously", "bypass", "--mode auto", "\"bash\":\"allow\""] {
            assert!(!all.contains(bad), "{} passes {bad}: {all}", p.name);
        }
        assert!(!p.skip_permissions);
    }
}

#[tokio::test]
async fn an_opencode_run_reports_the_tokens_and_cost_of_its_steps_summed_and_antigravity_reports_nothing() {
    let help = super::super::opencode::OpenCode.required_options().join(" ");
    let steps = r#"{"type":"step_finish","sessionID":"s","part":{"type":"step-finish","cost":0.01,"tokens":{"input":100,"output":10}}}
{"type":"step_finish","sessionID":"s","part":{"type":"step-finish","cost":0.02,"tokens":{"input":200,"output":20}}}
{"type":"text","sessionID":"s","part":{"type":"text","text":"All done."}}"#;
    let r = tool_rig(CoderTool::Opencode, Arc::new(super::super::opencode::OpenCode), &help, &print_of(steps)).await;
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = log.clone();
    r.agent.set_usage_tap(Arc::new(move |_, reported| sink.lock().unwrap().push(reported)));
    let child = r.agent.start_coder(CoderRequest { profile: profile_of(CoderTool::Opencode, CoderMode::Edit), ..r.request("job-oc-usage") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    let said: Vec<_> = log.lock().unwrap().iter().filter(|x| x.model.as_deref().is_none_or(|m| !m.contains("::"))).cloned().collect();
    assert_eq!((said[0].requests, said[0].input_tokens, said[0].output_tokens), (Some(2), Some(300), Some(30)));
    assert!((said[0].cost.unwrap() - 0.03).abs() < 1e-9, "{:?}", said[0].cost);

    // Antigravity's output has no counts: everything is "not reported".
    let help = super::super::agy::Agy.required_options().join(" ");
    let r = tool_rig(CoderTool::Agy, Arc::new(super::super::agy::Agy), &help, &print_of(include_str!("fixtures/agy-print.jsonl"))).await;
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = log.clone();
    r.agent.set_usage_tap(Arc::new(move |_, reported| sink.lock().unwrap().push(reported)));
    let child = r.agent.start_coder(CoderRequest { profile: profile_of(CoderTool::Agy, CoderMode::Edit), ..r.request("job-agy-usage") }).await.unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    let said: Vec<_> = log.lock().unwrap().iter().filter(|x| x.model.as_deref().is_none_or(|m| !m.contains("::"))).cloned().collect();
    assert_eq!((said[0].input_tokens, said[0].output_tokens, said[0].cost), (None, None, None));
}

#[tokio::test]
async fn the_feed_tells_the_engine_what_the_stream_has_counted_at_each_turn_and_each_step() {
    let r = rig().await;
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    {
        let seen = seen.clone();
        r.agent.set_stream_tap(Arc::new(move |_, s| seen.lock().unwrap().push((s.requests, s.input_tokens, s.output_tokens))));
    }
    r.tool("echo '{\"k\":\"turn\"}'\necho '{\"k\":\"tokens\",\"input\":20,\"output\":5}'\necho '{\"k\":\"turn\"}'\necho '{\"k\":\"tokens\",\"input\":10,\"output\":2}'\necho '{\"k\":\"final\",\"ok\":true,\"text\":\"x\"}'");
    let child = r.start("job-stream").await;
    r.wait(&child.id, ChildStatus::Done).await;
    assert_eq!(*seen.lock().unwrap(), [(1, None, None), (1, Some(20), Some(5)), (2, Some(20), Some(5)), (2, Some(30), Some(7))], "sums so far, one report per event");
}
