//! The pull request step against the fake forge (workflows.md section 30.9): asked once per pushed branch, opened only on the owner's
//! answer with the card's values, the run's own data as bounded text, and "no forge is set up" without one.

use serde_json::json;

use super::super::model::{CommitLine, Round, RunBase, StackEntry, Task, TaskState, TaskTree};
use super::super::push::Facts;
use super::super::push_step::{PushEntry, PushState};
use super::*;

const RUN: &str = "run_0a1b2c3d";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn run(title: &str) -> Run {
    let def = super::super::Definition::parse("name: p\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    isolation: worktree\n    worker: {kind: subagent, profile: implementer}\n  - id: push\n    role: orchestrator\n    do: push\n  - id: pr\n    role: orchestrator\n    do: pull_request\n", "p", &|_, _| true).unwrap();
    let now = chrono::Utc::now();
    let mut r: Run = serde_json::from_value(json!({"id": RUN, "workflow": "p", "definition": def, "project": "/p", "goal": "g", "title": title, "state": "done", "runSession": "s", "createdAt": now, "updatedAt": now})).unwrap();
    r.base = Some(RunBase { branch: "master".into(), sha: SHA.into(), dirty: false });
    for n in 1..=2u32 {
        let mut t = Task::new(&format!("T{n}"), &format!("Task {n}\u{202e} title"));
        t.state = TaskState::Done;
        let base = if n == 1 { "master".to_string() } else { format!("kagent/{RUN}/t1") };
        t.worktree = Some(TaskTree { n, path: format!("/p/.kagent/worktrees/{RUN}-t{n}"), branch: format!("kagent/{RUN}/t{n}"), base_branch: base, base_sha: SHA.into(), base_kind: if n == 1 { "project".into() } else { "task".into() }, also_depends: vec![] });
        let mut round = Round::new(1, String::new());
        round.commit = Some(SHA.into());
        t.rounds.push(round);
        r.tasks.push(t);
        r.stack.push(StackEntry { order: n, task: format!("T{n}"), title: String::new(), state: "done".into(), branch: String::new(), base_branch: String::new(), base_sha: String::new(), base_kind: String::new(), commits: vec![], commit_count: 0, worktree: String::new(), worktree_state: String::new(), verified: "cargo test\u{1b}[31m".into(), not_verified: String::new(), also_depends: vec![], engine_checks: None });
        let facts = Facts { remote: "origin".into(), host: "github.com".into(), path: "o/r.git".into(), branch: format!("ship/{RUN}/t{n}"), sha: SHA.into(), previous: None, commits: vec![CommitLine { sha: SHA.into(), subject: "KAgent: round 1".into() }], commit_count: 1, files: 2, url_hash: "h".into() };
        r.pushes.push(PushEntry { task: format!("T{n}"), n, state: PushState::Pushed, facts: Some(facts), fingerprint: "f".into(), reason: String::new(), pushed: Some(SHA.into()), pushed_at: None, pull_request: None, failed_at: None, address_note: String::new() });
    }
    r
}

fn with_cards(mut r: Run, has_forge: bool) -> Run {
    let cards: Vec<_> = r.pushes.iter().map(|e| after_push(&r, e, "ship/", has_forge)).collect();
    for (e, c) in r.pushes.iter_mut().zip(cards) {
        e.pull_request = c;
    }
    r
}

#[test]
fn the_request_is_the_runs_own_data_bounded_and_based_on_the_tasks_base() {
    let r = with_cards(run(&format!("Fix it \u{1b}]0;x\u{7}{}", "x".repeat(300))), true);
    let one = r.pushes[0].pull_request.clone().unwrap();
    assert_eq!(one.state, PullState::Asking);
    assert_eq!((one.request.base.as_str(), one.request.head.as_str()), ("master", format!("ship/{RUN}/t1").as_str()), "the default branch may be the base: a request, not a write");
    assert!(one.request.title.starts_with("KAgent: Fix it") && one.request.title.chars().count() <= MAX_TITLE && !one.request.title.contains('\u{1b}'));
    assert!(one.request.body.contains("cargo test") && !one.request.body.contains('\u{1b}') && !one.request.body.contains('\u{202e}') && one.request.body.contains("KAgent never merges"));
    assert!(one.request.body.chars().count() <= MAX_BODY);
    // A dependent task's base is its parent's pushed branch.
    assert_eq!(r.pushes[1].pull_request.as_ref().unwrap().request.base, format!("ship/{RUN}/t1"));
    // Not pushed: no card.
    let mut denied = r.pushes[0].clone();
    denied.state = PushState::Denied;
    assert!(after_push(&r, &denied, "ship/", true).is_none());
}

#[test]
fn it_opens_only_on_the_answer_with_the_cards_values() {
    let r = with_cards(run("Fix it"), true);
    let forge = FakeForge::default();
    let card = r.pushes[0].pull_request.clone().unwrap();
    for wrong in ["", "yes", "f"] {
        assert!(answer(&r, "T1", wrong, true, Some(&forge)).unwrap_err().contains("changed since you were asked"), "{wrong}");
    }
    assert!(forge.opened.lock().unwrap().is_empty());
    let (p, lines) = answer(&r, "T1", &card.fingerprint, true, Some(&forge)).unwrap();
    assert_eq!((p.state, p.number, p.url.as_deref()), (PullState::Opened, Some(1), Some("https://forge.test/o/r.git/pull/1")));
    let asked = forge.opened.lock().unwrap().clone();
    assert_eq!((asked[0].0.as_str(), asked[0].1.as_str(), asked[0].2.clone()), ("github.com", "o/r.git", card.request.clone()));
    let states: Vec<&str> = lines.iter().map(|(_, v)| v["pullRequest"]["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["approved", "opened"]);
    let mut done = r.clone();
    done.pushes[0].pull_request = Some(p);
    assert!(answer(&done, "T1", &card.fingerprint, true, Some(&forge)).unwrap_err().contains("is open"));
    // No: denied, the forge is not asked.
    let (no, _) = answer(&r, "T2", "", false, Some(&forge)).unwrap();
    assert_eq!(no.state, PullState::Denied);
    assert_eq!(forge.opened.lock().unwrap().len(), 1);
    // The forge's refusal is kept as cleaned text.
    let failing = FakeForge { fail: Some("422 \u{1b}[2Jvalidation failed".into()), ..Default::default() };
    let (f, _) = answer(&r, "T1", &card.fingerprint, true, Some(&failing)).unwrap();
    assert_eq!((f.state, f.reason.as_str()), (PullState::Failed, "422 [2Jvalidation failed"));
}

#[test]
fn without_a_forge_the_step_prints_the_command_and_opens_nothing() {
    let r = with_cards(run("Fix it"), false);
    let card = r.pushes[0].pull_request.clone().unwrap();
    assert_eq!(card.state, PullState::NoForge);
    assert_eq!(card.reason, format!("no forge is set up: open it yourself: gh pr create --base 'master' --head 'ship/{RUN}/t1'"));
    assert!(answer(&r, "T1", &card.fingerprint, true, None).unwrap_err().starts_with("no forge is set up"));
}

/// Security review 7: the printed command quotes every value, and a base or head outside the plain branch characters is refused.
#[test]
fn the_printed_command_is_quoted_and_a_hostile_branch_is_refused() {
    let plain = PullRequest { base: "master".into(), head: format!("ship/{RUN}/t1"), title: "t".into(), body: "b".into() };
    assert_eq!(command(&plain), format!("gh pr create --base 'master' --head 'ship/{RUN}/t1'"));
    for bad in ["x;touch /tmp/p", "$(id)", "-x", "a'b", "a b", "a\u{202e}b", ""] {
        let mut r = run("Fix it");
        r.tasks[0].worktree.as_mut().unwrap().base_branch = bad.into();
        let card = after_push(&r, &r.pushes[0], "ship/", false).unwrap();
        assert_eq!(card.state, PullState::Refused, "{bad:?}");
        assert!(card.reason.contains("not a plain branch name") && !card.reason.contains("gh pr create"), "{bad:?}: {}", card.reason);
        let mut with = r.clone();
        with.pushes[0].pull_request = Some(card);
        assert!(answer(&with, "T1", "", true, Some(&FakeForge::default())).unwrap_err().contains("refused"), "{bad:?}");
    }
    // A quote inside a value is written '\'' (no such branch passes the check; the quoting does not rely on it).
    let odd = PullRequest { base: "a'b".into(), head: "h".into(), title: String::new(), body: String::new() };
    assert_eq!(command(&odd), "gh pr create --base 'a'\\''b' --head 'h'");
}
