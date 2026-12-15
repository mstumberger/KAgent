//! The team build of a ticket (factory.md section 7): the owner's choice beside Go and `desk.build`, the team's workflow and its checks,
//! and a team run of a ticket counted as the ticket's build. A fake `claude` in a temporary folder plans; Codex is not installed here.

use std::sync::Arc;

use kagent_core::agent::children::CoderTool;

use super::go::{is_build, Caller, TEAM_WORKFLOW};
use super::settings::Build;
use super::tests_go::build_rig;
use super::{DeskError, Phase};
use crate::coders::adapter::fake::Fake;
use crate::tickets::Kind;

/// The rig of the go with Codex known as a tool (its profiles exist) but not installed (its program is a path that does not exist).
async fn team_rig() -> super::tests::Rig {
    let r = build_rig().await;
    r.coders.register(Arc::new(Fake { tool: CoderTool::Codex, ..Fake::claude() }));
    r
}

#[tokio::test]
async fn a_go_with_the_team_starts_the_team_workflow_and_a_bad_team_workflow_starts_nothing() {
    let r = team_rig().await;
    let engine = r.desk.engine.get().unwrap().clone();
    let t = r.create(Kind::Project, None);
    let e = r.phase(&t.key, Phase::Planned).await;
    let hash = e.plan_hash.clone().unwrap();
    // A workflow without a team, or none at all, is refused before anything starts.
    for (name, says) in [("implement-review", "has no team"), ("no-such-crew", "desk.teamWorkflow 'no-such-crew'")] {
        r.settings.write().unwrap().patch(serde_json::json!({"desk": {"teamWorkflow": name}})).unwrap();
        let err = r.desk.go_with(&t.key, &hash, Caller::OwnerWindow, Some(Build::Team)).await.unwrap_err();
        assert!(matches!(&err, DeskError::Invalid(m) if m.contains(says)), "{err:?}");
        assert_eq!(r.desk.files.load(&t.key).unwrap().phase, Phase::Planned, "nothing started");
    }
    r.settings.write().unwrap().patch(serde_json::json!({"desk": {"teamWorkflow": TEAM_WORKFLOW}})).unwrap();
    // The view tells the page what Go starts by default.
    let view = r.desk.view(&t.key).unwrap();
    assert_eq!((view.build, view.team_workflow.as_str()), (Build::Single, TEAM_WORKFLOW));
    let view = r.desk.go_with(&t.key, &hash, Caller::OwnerWindow, Some(Build::Team)).await.unwrap();
    let run = engine.get(view.build_run.as_deref().unwrap()).unwrap();
    assert_eq!((run.workflow.as_str(), run.ticket.as_deref()), (TEAM_WORKFLOW, Some(t.key.as_str())));
    assert!(run.definition.has_team() && is_build(&run), "a team run of a ticket is the ticket's build");
    assert!(r.notes(&t.key).iter().any(|n| n == &format!("Go by the owner (in the window): run {} builds plan 1 with the team ({TEAM_WORKFLOW}).", run.id)), "{:?}", r.notes(&t.key));
    let _ = engine.stop_run(&run.id).await;
}

#[tokio::test]
async fn a_go_without_a_choice_and_a_spoken_go_follow_the_setting() {
    let r = team_rig().await;
    let engine = r.desk.engine.get().unwrap().clone();
    r.settings.write().unwrap().patch(serde_json::json!({"desk": {"build": "team"}})).unwrap();
    let a = r.create(Kind::Project, None);
    let b = r.create(Kind::Project, None);
    let ea = r.phase(&a.key, Phase::Planned).await;
    let eb = r.phase(&b.key, Phase::Planned).await;
    let run_a = r.desk.go(&a.key, ea.plan_hash.as_deref().unwrap(), Caller::OwnerWindow).await.unwrap().build_run.unwrap();
    assert_eq!(engine.get(&run_a).unwrap().workflow, TEAM_WORKFLOW);
    let _ = engine.stop_run(&run_a).await;
    // By voice the owner saw no choice: the setting wins over anything passed.
    let run_b = r.desk.go_with(&b.key, eb.plan_hash.as_deref().unwrap(), Caller::OwnerVoice, Some(Build::Single)).await.unwrap().build_run.unwrap();
    assert_eq!(engine.get(&run_b).unwrap().workflow, TEAM_WORKFLOW);
    let _ = engine.stop_run(&run_b).await;
}
