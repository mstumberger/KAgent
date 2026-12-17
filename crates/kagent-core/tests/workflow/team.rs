//! The team at the plan gate (workflows.md sections 26.1 to 26.3): the roster's rules, the assignee checked like every rule of the
//! plan, who can run and who can review said before anything runs, and the owner's assignee at the gate.

use kagent_core::workflow::{Definition, RunState, TaskEdit};
use serde_json::json;

use super::rig::*;
use super::team_rig::*;

const GOAL: &str = "build three things";
const PLAN_TAG: &str = "claude-plan";

fn parse(text: &str) -> Result<Definition, String> {
    Definition::parse(text, "crew", &known_profile)
}

#[test]
fn a_roster_is_read_and_each_rule_names_its_field() {
    let ok = team_yaml("crew", &format!("{CLAUDE}{CODEX}{LOCAL}"), 2);
    let d = parse(&ok).unwrap();
    assert_eq!(d.member_names(), ["claude", "codex", "local"]);
    assert_eq!(d.member("codex").unwrap().limit(), 1);
    // The emitter writes the roster and reads it back as it was.
    let text = kagent_core::workflow::emit::to_yaml(&d).unwrap();
    assert_eq!(parse(&text).unwrap(), d, "{text}");
    let err = |members: &str| parse(&team_yaml("crew", members, 2)).unwrap_err();
    assert!(err(&format!("{CLAUDE}{CLAUDE}")).starts_with("team[1].name: `claude` is used by an earlier member"));
    assert!(err(&CLAUDE.replace("name: claude", "name: Claude")).starts_with("team[0].name"));
    assert!(err(&LOCAL.replace("    model: \"test::local\"\n", "")).starts_with("team[0].model: a member on one of KAgent's own models names its model ref"));
    assert!(err(&CODEX.replace("good_for", "model: \"a::b\"\n    good_for")).starts_with("team[0].model: a coding agent uses the model of its profile"));
    assert!(err(&CODEX.replace("codex-edit", "ghost-edit")).starts_with("team[0].worker.profile: no coding agent profile 'ghost-edit'"));
    assert!(err(&format!("{CODEX}    limit: 12\n")).starts_with("team[0].limit: 1 to 8, not 12"));
    assert!(err(&CODEX.replace("\"mechanical edits and tests\"", "\"\"")).starts_with("team[0].good_for"));
    assert!(err(&format!("{CODEX}    colour: red\n")).contains("team[0]: unknown field `colour`"));
    // With a team the members are the workers, the plan is the owner's to see, and each task has its own worktree and write-set.
    assert!(parse(&ok.replace("    write_set: required\n", "    write_set: required\n    worker: {kind: coder, profile: claude-edit}\n")).unwrap_err().contains("with a team the members are the workers: leave `worker` out of the implementer step"));
    assert!(parse(&ok.replace("    gate: owner\n", "")).unwrap_err().contains("a team needs a planner step with `gate: owner`"));
    assert!(parse(&ok.replace("    isolation: worktree\n", "")).unwrap_err().contains("`isolation: worktree` and `write_set: required`"));
    assert!(parse(&ok.replace("    write_set: required\n", "")).unwrap_err().contains("`isolation: worktree` and `write_set: required`"));
    // Without a team the steps still need their worker, as before.
    let none = ok.split("steps:").nth(1).map(|s| format!("name: crew\ndescription: d\nsteps:{s}")).unwrap();
    assert!(parse(&none).unwrap_err().contains("steps[1].worker: a implementer step needs"));
}

async fn at_gate(w: &Wf, fake: &TeamCoder, plan: String) -> String {
    fake.act(PLAN_TAG, Act::Say(plan));
    let id = w.start("crew", GOAL).await.id;
    w.until_state(&id, RunState::AwaitingApproval).await;
    id
}

#[tokio::test]
async fn the_gate_shows_who_does_what_and_the_owner_changes_an_assignee() {
    let (w, fake) = team("crew", &format!("{CLAUDE}{CODEX}{LOCAL}"), 2).await;
    super::worktree::gitify(&w);
    let id = at_gate(&w, &fake, team_plan(&[("T1", &[], "a.txt", json!("claude")), ("T2", &[], "b.txt", json!(" codex "))])).await;
    let run = w.run(&id);
    assert_eq!(run.tasks.iter().map(|t| t.team.as_ref().unwrap().assignee.as_str()).collect::<Vec<_>>(), ["claude", "codex"]);
    // The planner was told who is there and what each is good for.
    let brief = &fake.jobs_of(PLAN_TAG)[0].text;
    assert!(brief.contains("- claude: design and anything that needs judgment (coder:claude-edit)") && brief.contains("- local: boilerplate (subagent:implementer on test::local)") && brief.contains("\"assignee\""), "{brief}");
    let view = w.engine.team_view(&run).unwrap();
    assert!(view.problems.is_empty(), "{:?}", view.problems);
    assert_eq!(view.members.iter().map(|m| (m.name.as_str(), m.tool.as_str(), m.ready)).collect::<Vec<_>>(), [("claude", "coder:claude", true), ("codex", "coder:codex", true), ("local", "model:test::local", true)]);
    // The owner's assignee is exactly a member's name; a changed one is his.
    let edit = |id: &str, who: Option<&str>| TaskEdit { id: id.into(), title: None, class: None, assignee: who.map(str::to_string) };
    let bad = w.engine.approve_plan(&id, Some(vec![edit("T1", Some("Codex")), edit("T2", None)])).unwrap_err();
    assert!(bad.to_string().contains("is a member of the team (claude, codex, local), not 'Codex'"), "{bad}");
    let run = w.engine.approve_plan(&id, Some(vec![edit("T1", None), edit("T2", Some("local"))])).unwrap();
    let t2 = run.task("T2").unwrap().team.clone().unwrap();
    assert_eq!((t2.assignee.as_str(), t2.by), ("local", kagent_core::workflow::class::ClassBy::Owner));
    assert_eq!(run.task("T1").unwrap().team.as_ref().unwrap().by, kagent_core::workflow::class::ClassBy::Planner);
    w.engine.stop_run(&id).await.unwrap();
}

#[tokio::test]
async fn an_unknown_assignee_is_sent_back_once_and_then_fails_the_plan() {
    let (w, fake) = team("crew", &format!("{CLAUDE}{CODEX}"), 2).await;
    super::worktree::gitify(&w);
    fake.act(PLAN_TAG, Act::Say(team_plan(&[("T1", &[], "a.txt", json!("gpt")), ("T2", &[], "b.txt", json!({"name": "codex"}))])));
    fake.act(PLAN_TAG, Act::Say(team_plan(&[("T1", &[], "a.txt", json!("Codex")), ("T2", &[], "b.txt", json!("codex"))])));
    let id = w.start("crew", GOAL).await.id;
    let run = w.until_state(&id, RunState::Failed).await;
    assert!(run.reason.starts_with("the planner did not return a valid plan: tasks[0].assignee: 'Codex' is not a member of the team: claude, codex"), "{}", run.reason);
    // The one repair request listed every problem.
    let jobs = fake.jobs_of(PLAN_TAG);
    assert_eq!(jobs.len(), 2);
    assert!(jobs[1].text.contains("tasks[0].assignee: 'gpt' is not a member of the team: claude, codex") && jobs[1].text.contains("tasks[1].assignee: name one member of the team"), "{}", jobs[1].text);
    assert!(run.tasks.is_empty() && fake.jobs_of("claude-edit").is_empty(), "nothing was built");
}

#[tokio::test]
async fn a_roster_of_one_cannot_review_itself_and_says_so_at_the_gate() {
    let (w, fake) = team("crew", CLAUDE, 1).await;
    super::worktree::gitify(&w);
    let id = at_gate(&w, &fake, team_plan(&[("T1", &[], "a.txt", json!("claude"))])).await;
    let view = w.engine.team_view(&w.run(&id)).unwrap();
    assert_eq!(view.problems, ["no member can review task T1 (claude): a member never reviews work of its own tool, and no other member is ready"]);
    assert!(w.notices().iter().any(|n| n.contains("the team cannot build it yet: no member can review task T1")), "{:?}", w.notices());
    let err = w.engine.approve_plan(&id, None).unwrap_err();
    assert!(err.to_string().contains("the team cannot build this plan: no member can review task T1"), "{err}");
    assert_eq!(w.run(&id).state, RunState::AwaitingApproval);
    assert!(fake.jobs_of("claude-edit").is_empty() && w.run(&id).tasks[0].worktree.is_none(), "nothing ran but the planner");
}

#[tokio::test]
async fn a_member_that_is_not_installed_is_said_at_the_gate_before_anything_runs() {
    let (w, fake) = team("crew", &format!("{CLAUDE}{CODEX}{LOCAL}"), 2).await;
    super::worktree::gitify(&w);
    fake.missing.lock().unwrap().insert("codex");
    let id = at_gate(&w, &fake, team_plan(&[("T1", &[], "a.txt", json!("codex"))])).await;
    assert!(fake.jobs_of(PLAN_TAG)[0].text.contains("- codex: mechanical edits and tests (coder:codex-edit) [not available now: Codex is not installed"), "the planner is told");
    let view = w.engine.team_view(&w.run(&id)).unwrap();
    let codex = view.members.iter().find(|m| m.name == "codex").unwrap();
    assert!(!codex.ready && codex.why.starts_with("Codex is not installed: install it"), "{codex:?}");
    assert!(view.problems[0].starts_with("task T1 is assigned to codex, which cannot run (Codex is not installed"), "{:?}", view.problems);
    assert!(w.engine.approve_plan(&id, None).is_err());
    // The owner gives it to another member there: claude writes, and local (not codex: not installed) can review it.
    let run = w.engine.approve_plan(&id, Some(vec![TaskEdit { id: "T1".into(), title: None, class: None, assignee: Some("claude".into()) }])).unwrap();
    assert_eq!(run.state, RunState::Working);
    w.engine.stop_run(&id).await.unwrap();
}
