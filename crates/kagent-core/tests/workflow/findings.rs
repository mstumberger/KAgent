//! OH-4 (workflows.md section 27): every finding has an id and is answered one by one; a declined finding stays declined without
//! evidence the engine verifies; the verdict is the engine's; the owner can reopen a declined finding. On the scripted model, a fake
//! coder and a team of fake coders.

use serde_json::json;

use kagent_core::workflow::findings::AnswerKind;
use kagent_core::workflow::{Decision, RunState, TaskState};

use super::coder::{coded, Play};
use super::rig::*;
use super::team_rig::{pass_text, team, team_plan, Act, CLAUDE, CODEX};

const IMPL: &str = "Implement T1: build the thing";
const REVIEW: &str = "Review T1: build the thing";
const GOAL: &str = "build the thing";

/// A review with one `must` finding on `file`.
fn must(file: &str, what: &str) -> Step {
    say(&format!("```json\n{}\n```", json!({"axes": axes(), "findings": [{"severity": "must", "file": file, "what": what, "why": "the reviewer thinks so"}]})))
}

#[tokio::test]
async fn a_reviewer_that_repeats_a_declined_finding_ends_the_loop_without_a_second_change() {
    let w = wf().await;
    w.model.script(IMPL, vec![say("built it"), say("built it\nf1: declined - the name is the task's own; renaming it is a preference")]);
    w.model.script(REVIEW, vec![must("src/cache.rs", "rename the cache to store"), must("src/cache.rs", "The cache should be renamed to store")]);
    let run = w.start("implement-review", GOAL).await;
    let run = w.until_state(&run.id, RunState::Done).await;
    let t = &run.tasks[0];
    assert_eq!((t.state, t.rounds.len()), (TaskState::Done, 2));
    assert_eq!(w.model.of(IMPL).len(), 2, "no third implementer round: the repeat did not go back");
    let f1 = &t.rounds[0].findings[0];
    assert_eq!((f1.id.as_str(), f1.answer.as_ref().map(|a| a.kind)), ("f1", Some(AnswerKind::Declined)));
    assert!(f1.answer.as_ref().unwrap().why.contains("preference"));
    let repeat = &t.rounds[1].findings[0];
    assert_eq!((repeat.id.as_str(), repeat.repeats.as_deref()), ("f2", Some("f1")));
    assert!(repeat.held.as_deref().unwrap().contains("without evidence KAgent could verify"), "{repeat:?}");
    // The engine's verdict: a round whose only must finding is held passes.
    assert_eq!(t.rounds[1].verdict, Some(kagent_core::workflow::model::Verdict::Pass));
    // The second reviewer was told the earlier finding, its answer and its state.
    let told = w.model.of(REVIEW)[1].users.join("\n");
    assert!(told.contains("f1 (must) rename the cache to store -> declined:") && told.contains("[declined (resolved)]"), "{told}");
    assert!(told.contains("You never pass or approve"), "{told}");
    // The report lists the declined finding with its reason, and the held repeat, as worker words.
    assert!(run.report.contains("|     declined f1: rename the cache to store - the name is the task's own") && run.report.contains("|     held f2 (repeats declined f1"), "{}", run.report);
}

#[tokio::test]
async fn a_return_that_skips_an_id_is_sent_back_once_and_a_second_miss_waits_for_the_owner() {
    let w = wf().await;
    w.model.script(IMPL, vec![say("built it"), say("fixed everything"), say("I fixed it, trust me"), fixed("third round", "f1")]);
    w.model.script(REVIEW, vec![must("a.rs", "the loop never ends"), pass()]);
    let run = w.start("implement-review", GOAL).await;
    let t = w.until_task(&run.id, "T1", TaskState::NeedsOwner).await;
    let asked = w.model.of(IMPL);
    assert_eq!(asked.len(), 3, "the first answer, its one retry");
    assert!(asked[2].users.last().unwrap().contains("your answer has no line for f1"), "{:?}", asked[2].users);
    let last = t.rounds.last().unwrap();
    assert_eq!(last.answers_missing, ["f1"]);
    assert!(w.notices().iter().any(|n| n.contains("the implementer did not answer finding f1")), "{:?}", w.notices());
    assert!(w.model.of(REVIEW).len() == 1, "a refused return is not reviewed");
    // One more round: the same finding goes back, is answered, and the review passes.
    w.engine.decide(&run.id, "T1", Decision::MoreRound).await.unwrap();
    let run = w.until_state(&run.id, RunState::Done).await;
    let f1 = &run.tasks[0].rounds[0].findings[0];
    assert_eq!(f1.answer.as_ref().map(|a| a.kind), Some(AnswerKind::Fixed));
}

#[tokio::test]
async fn a_coder_that_skips_an_id_gets_a_new_run_with_the_problem() {
    let (w, fake) = coded().await;
    fake.play(Play::Report(&["a.rs"], "first try"));
    fake.play(Play::Report(&["a.rs"], "second try, all good"));
    fake.play(Play::Report(&["a.rs"], "third try\nf1: partly - the loop ends; the retry count is left for another task"));
    w.model.script(REVIEW, vec![must("a.rs", "the loop never ends"), pass()]);
    let run = w.start("coded", GOAL).await;
    let run = w.until_state(&run.id, RunState::Done).await;
    let started = fake.started.lock().unwrap();
    assert_eq!(started.len(), 3, "the first run, the round with the findings, its retry as a new run");
    assert!(started[2].text.contains("your answer has no line for f1"), "{}", started[2].text);
    assert_eq!(run.tasks[0].rounds[0].findings[0].answer.as_ref().map(|a| a.kind), Some(AnswerKind::Partly));
}

#[tokio::test]
async fn the_owner_reopens_a_declined_finding_and_it_goes_back() {
    let w = wf().await;
    w.model.script(IMPL, vec![say("r1"), say("r2\nf1: declined - out of scope"), fixed("r3", "f2"), say("r4\nf1: fixed - moved it after all\nf3: fixed - the error is returned")]);
    w.model.script(REVIEW, vec![must("a.rs", "move the parser"), must("b.rs", "the loop never ends"), must("c.rs", "the error is lost"), pass()]);
    let run = w.start("implement-review", GOAL).await;
    let id = run.id.clone();
    w.until_task(&id, "T1", TaskState::NeedsOwner).await;
    // Only a declined finding is reopened, and only by its id.
    assert!(w.engine.reopen_finding(&id, "T1", "f3").unwrap_err().to_string().contains("not declined"));
    assert!(w.engine.reopen_finding(&id, "T1", "f9").unwrap_err().to_string().contains("no finding"));
    let r = w.engine.reopen_finding(&id, "T1", "f1").unwrap();
    let t = r.task("T1").unwrap();
    assert_eq!((t.state, t.extra_rounds), (TaskState::Changes, 1));
    let run = w.until_state(&id, RunState::Done).await;
    let back = w.model.of(IMPL)[3].users.join("\n");
    assert!(back.contains("f1 MUST (a.rs): move the parser") && back.contains("f3 MUST (c.rs)"), "{back}");
    let f1 = &run.tasks[0].rounds[0].findings[0];
    assert_eq!((f1.answer.as_ref().map(|a| a.kind), f1.earlier.len()), (Some(AnswerKind::Fixed), 1));
    // A done task is not reopened.
    assert!(w.engine.reopen_finding(&id, "T1", "f1").is_err());
}

#[tokio::test]
async fn the_teams_reviewer_is_held_to_the_same_rule() {
    let (w, fake) = team("crew", &format!("{CLAUDE}{CODEX}"), 1).await;
    super::worktree::gitify(&w);
    fake.act("claude-plan", Act::Say(team_plan(&[("T1", &[], "a.txt", json!("codex"))])));
    fake.act("codex-edit", Act::Write(vec![("a.txt", "a\n".into())], "Result: made a.txt"));
    let finding = |what: &str| format!("```json\n{}\n```", json!({"axes": axes(), "findings": [{"severity": "must", "file": "a.txt", "what": what}]}));
    fake.act("claude-plan", Act::Say(finding("a.txt should end with two newlines")));
    fake.act("codex-edit", Act::Write(vec![("a.txt", "a\n".into())], "Result: kept a.txt\nf1: declined - one newline is the project's style"));
    fake.act("claude-plan", Act::Say(finding("a.txt should end with two newlines")));
    fake.act("claude-plan", Act::Say(pass_text()));
    let id = w.start("crew", GOAL).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    w.engine.approve_plan(&id, None).unwrap();
    let run = w.until_state(&id, RunState::Done).await;
    let t = run.task("T1").unwrap();
    assert_eq!(fake.jobs_of("codex-edit").len(), 2, "the repeat of the declined finding went back to nobody");
    assert!(t.rounds[1].findings[0].held.is_some(), "{:?}", t.rounds[1].findings);
    assert_eq!(t.team.as_ref().unwrap().join.as_ref().map(|j| j.how.as_str()), Some("fast-forward"));
}
