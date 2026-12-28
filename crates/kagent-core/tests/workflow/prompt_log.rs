//! A worker's first model request is kept in the run's folder (workflows.md section 33.3), once, without the session's mark.

use kagent_core::workflow::prompt_log::{path_of, write_once, SentMessage, SentPrompt, CUT_NOTE, MAX_BYTES};
use kagent_core::workflow::RunState;

use super::protect_tools::Extra;
use super::rig::*;

fn read(w: &Wf, run: &str, session: &str) -> SentPrompt {
    let path = path_of(&w.engine.run_folder(run), session).unwrap();
    serde_json::from_slice(&std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))).unwrap()
}

/// The mark the system text of a request names.
fn mark_of(system: &str) -> &str {
    system.split_once("carries this conversation's mark ").and_then(|(_, rest)| rest.split_once(' ')).expect("the request names a mark").0
}

async fn redacting() -> Wf {
    wf_extra(true, Extra { redactor: true, ..Extra::default() }).await
}

/// A run of one task that goes two rounds: the implementer's session is used twice.
async fn two_rounds(w: &Wf) -> String {
    // The daemon's cut; here one that leaves everything.
    w.engine.set_prompt_filter(std::sync::Arc::new(|_| {}));
    w.model.script("Plan: build the thing", vec![plan(&[("T1", &[], &["a.rs"])])]);
    w.model.script("Implement T1: Title T1", vec![say("first try"), fixed("second try", "f1")]);
    w.model.script("Review T1: Title T1", vec![changes("more"), pass()]);
    let run = w.start("plan-implement-review", "build the thing").await;
    w.until_state(&run.id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&run.id, None).unwrap();
    w.until_state(&run.id, RunState::Done).await;
    run.id
}

#[tokio::test]
async fn the_first_request_of_each_worker_is_written_once() {
    let w = redacting().await;
    let id = two_rounds(&w).await;
    let run = w.run(&id);
    let planner = run.planner_session.clone().unwrap();
    let implementer = w.session_of(&id, "T1", "implementer");
    let reviewer = w.session_of(&id, "T1", "reviewer");
    for (session, role, task, tag) in [(&planner, "planner", "", "Plan: build the thing"), (&implementer, "implementer", "T1", "Implement T1: Title T1"), (&reviewer, "reviewer", "T1", "Review T1: Title T1")] {
        let kept = read(&w, &id, session);
        let first = w.model.of(tag)[0].clone();
        assert_eq!((kept.session.as_str(), kept.role.as_str(), kept.task.as_str(), kept.cut), (session.as_str(), role, task, false));
        assert_eq!(kept.messages.len(), first.n_messages, "{role}: the first request, not a later one");
        assert_eq!(kept.tools, first.tools);
        assert_eq!(kept.model, first.model);
        assert!(!kept.messages.iter().any(|m| m.role == "assistant"));
    }
    assert!(w.model.of("Implement T1: Title T1").len() >= 2, "the implementer asked again");
    let files = std::fs::read_dir(w.engine.run_folder(&id).join("prompts")).unwrap().count();
    assert_eq!(files, run.tasks[0].workers.iter().map(|w| &w.session).collect::<std::collections::BTreeSet<_>>().len() + 1);
}

#[tokio::test]
async fn the_sessions_mark_is_not_in_sent() {
    let w = redacting().await;
    let id = two_rounds(&w).await;
    let implementer = w.session_of(&id, "T1", "implementer");
    let seen = w.model.of("Implement T1: Title T1")[0].clone();
    let mark = mark_of(&seen.system);
    assert_eq!(mark.len(), 12);
    let text = std::fs::read_to_string(path_of(&w.engine.run_folder(&id), &implementer).unwrap()).unwrap();
    assert!(!text.contains(mark), "the mark is taken out");
    let kept = read(&w, &id, &implementer);
    let sentence = kagent_core::agent::note_mark::system_line(mark);
    assert_eq!(kept.system, seen.system.replace(&sentence, ""), "and nothing else of the system text changes");
}

#[tokio::test]
async fn an_engine_without_the_daemons_cut_keeps_no_request() {
    let w = wf().await;
    w.model.script("Plan: build the thing", vec![plan(&[("T1", &[], &["a.rs"])])]);
    let run = w.start("plan-implement-review", "build the thing").await;
    w.until_state(&run.id, RunState::AwaitingApproval).await;
    assert!(!w.engine.run_folder(&run.id).join("prompts").exists());
}

#[tokio::test]
async fn an_engine_without_a_redactor_keeps_no_request() {
    let w = wf().await;
    w.engine.set_prompt_filter(std::sync::Arc::new(|_| {}));
    w.model.script("Plan: build the thing", vec![plan(&[("T1", &[], &["a.rs"])])]);
    let run = w.start("plan-implement-review", "build the thing").await;
    w.until_state(&run.id, RunState::AwaitingApproval).await;
    assert!(!w.engine.run_folder(&run.id).join("prompts").exists());
}

#[test]
fn a_request_over_the_cap_is_cut_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_of(dir.path(), "s-1").unwrap();
    let big = "é\n".repeat(MAX_BYTES);
    let prompt = SentPrompt { session: "s-1".into(), role: "planner".into(), task: String::new(), model: "p::m".into(), system: "short".into(), messages: vec![SentMessage { role: "user".into(), content: big }], tools: vec![], left_out: vec![], cut: false };
    write_once(&path, prompt).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.len() <= MAX_BYTES, "{}", bytes.len());
    let kept: SentPrompt = serde_json::from_slice(&bytes).unwrap();
    assert!(kept.cut && kept.messages[0].content.ends_with(CUT_NOTE) && kept.system == "short");
}
