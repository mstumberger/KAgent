//! The push step's cards and the owner's answer (workflows.md section 30.8), over a real repository and a bare remote of the test.

use serde_json::json;

use super::super::model::{CommitLine, Round, RunBase, TaskTree};
use super::super::push::tests::{on, Rig, RUN};
use super::super::push_names::PushPolicy;
use super::*;

const DEF: &str = "name: p\ndescription: d\nsteps:\n  - id: build\n    role: implementer\n    for_each: task\n    isolation: worktree\n    worker: {kind: subagent, profile: implementer}\n  - id: review\n    role: reviewer\n    for_each: task\n    worker: {kind: subagent, profile: reviewer}\n    on_changes: {back_to: build, max_rounds: 3, then: owner}\n  - id: push\n    role: orchestrator\n    do: push\n  - id: wrap\n    role: orchestrator\n    do: summary\n";

fn run_of(rig: &Rig, commits: &[&str]) -> Run {
    let def = super::super::Definition::parse(DEF, "p", &|_, _| true).unwrap();
    let now = Utc::now();
    let mut run: Run = serde_json::from_value(json!({"id": RUN, "workflow": "p", "definition": def, "project": rig.project, "goal": "g", "title": "Make it", "state": "done", "runSession": "s", "createdAt": now, "updatedAt": now})).unwrap();
    run.base = Some(RunBase { branch: "master".into(), sha: rig.base.clone(), dirty: false });
    let mut t = Task::new("T1", "one");
    t.state = TaskState::Done;
    t.worktree = Some(TaskTree { n: 1, path: rig.tree.clone(), branch: rig.branch.clone(), base_branch: "master".into(), base_sha: rig.base.clone(), base_kind: "project".into(), also_depends: vec![] });
    for (i, c) in commits.iter().enumerate() {
        let mut r = Round::new(i as u32 + 1, String::new());
        r.commit = Some(c.to_string());
        t.rounds.push(r);
    }
    run.tasks.push(t);
    run.push_address = Some(rig.address.clone());
    run
}

fn seam(rig: &Rig) -> Option<Seam> {
    Some(rig.seam())
}

fn done(a: Answer) -> PushEntry {
    match a {
        Answer::Done(e) => e,
        Answer::Again(_, why) => panic!("asked again: {why}"),
    }
}

#[test]
fn with_pushing_off_the_step_says_so_and_pushes_nothing() {
    let rig = Rig::new();
    let one = rig.round(1);
    let mut run = run_of(&rig, &[&one]);
    let (entries, _) = prepare(&run, &PushPolicy::default(), seam(&rig).as_ref());
    assert_eq!((entries[0].state, entries[0].reason.as_str()), (PushState::Refused, "pushing is off (workflows.push.enabled)"));
    run.pushes = entries;
    let (a, _) = answer(&run, "T1", "x", true, &PushPolicy::default(), seam(&rig).as_ref()).unwrap();
    assert!(matches!(a, Answer::Again(_, ref why) if why.starts_with("pushing is off")), "{a:?}");
    assert_eq!(rig.remote_tip(), None);
}

#[test]
fn each_push_asks_and_only_the_answer_with_the_cards_values_pushes() {
    let rig = Rig::new();
    let one = rig.round(1);
    let mut run = run_of(&rig, &[&one]);
    let (entries, lines) = prepare(&run, &on(), seam(&rig).as_ref());
    let e = &entries[0];
    assert_eq!(e.state, PushState::Asking);
    let f = e.facts.clone().unwrap();
    assert_eq!((f.branch.as_str(), f.commit_count, f.previous.as_deref()), (format!("kagent/{RUN}/t1").as_str(), 1, None));
    assert_eq!(f.commits, vec![CommitLine { sha: one.clone(), subject: format!("KAgent: run {RUN} task t1 round 1") }]);
    assert_eq!(lines[0].1["push"]["state"], "asked");
    assert_eq!(rig.remote_tip(), None, "asking pushes nothing");
    run.pushes = entries.clone();
    // Any other value (a remembered answer, a guess) is not the card's: asked again, nothing pushed.
    for wrong in ["", "yes", "always", &"0".repeat(64)] {
        let (a, _) = answer(&run, "T1", wrong, true, &on(), seam(&rig).as_ref()).unwrap();
        assert!(matches!(a, Answer::Again(ref again, _) if again.state == PushState::Asking), "{wrong}: {a:?}");
    }
    assert_eq!(rig.remote_tip(), None);
    let (a, lines) = answer(&run, "T1", &e.fingerprint, true, &on(), seam(&rig).as_ref()).unwrap();
    let pushed = done(a);
    assert_eq!((pushed.state, pushed.pushed.as_deref()), (PushState::Pushed, Some(one.as_str())));
    assert_eq!(rig.remote_tip().as_deref(), Some(one.as_str()));
    let states: Vec<&str> = lines.iter().map(|(_, v)| v["push"]["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["approved", "done"]);
    assert_eq!(lines[1].1["push"]["host"], "local");
    // A pushed entry is not answered again.
    run.pushes = vec![pushed.clone()];
    assert!(answer(&run, "T1", &e.fingerprint, true, &on(), seam(&rig).as_ref()).unwrap_err().contains("is done"));
    // The same commit stays pushed; a new round asks again with the lease of what was pushed.
    assert_eq!(prepare(&run, &on(), seam(&rig).as_ref()).0[0].state, PushState::Pushed);
    let two = rig.round(2);
    let mut run2 = run_of(&rig, &[&one, &two]);
    run2.pushes = run.pushes.clone();
    let (again, _) = prepare(&run2, &on(), seam(&rig).as_ref());
    assert_eq!((again[0].state, again[0].facts.as_ref().unwrap().previous.as_deref()), (PushState::Asking, Some(one.as_str())));
    run2.pushes = again.clone();
    let second = done(answer(&run2, "T1", &again[0].fingerprint, true, &on(), seam(&rig).as_ref()).unwrap().0);
    assert_eq!((second.state, second.pushed.as_deref()), (PushState::Pushed, Some(two.as_str())));
    assert_eq!(rig.remote_tip().as_deref(), Some(two.as_str()));
}

#[test]
fn no_is_final_and_a_changed_tip_asks_again() {
    let rig = Rig::new();
    let one = rig.round(1);
    let mut run = run_of(&rig, &[&one]);
    run.pushes = prepare(&run, &on(), seam(&rig).as_ref()).0;
    let card = run.pushes[0].fingerprint.clone();
    // A new commit lands in the records after the card was shown.
    let two = rig.round(2);
    let mut moved = run_of(&rig, &[&one, &two]);
    moved.pushes = run.pushes.clone();
    let (a, lines) = answer(&moved, "T1", &card, true, &on(), seam(&rig).as_ref()).unwrap();
    match a {
        Answer::Again(e, why) => {
            assert!(why.contains("changed since you were asked"), "{why}");
            assert_eq!((e.state, e.facts.as_ref().unwrap().sha.as_str()), (PushState::Asking, two.as_str()));
            assert_ne!(e.fingerprint, card);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(lines[0].1["push"]["state"], "asked");
    assert_eq!(rig.remote_tip(), None);
    // No: denied, and it stays denied for that commit.
    let denied = done(answer(&run, "T1", &card, false, &on(), seam(&rig).as_ref()).unwrap().0);
    assert_eq!(denied.state, PushState::Denied);
    run.pushes = vec![denied];
    assert_eq!(prepare(&run, &on(), seam(&rig).as_ref()).0[0].state, PushState::Denied);
    assert_eq!(rig.remote_tip(), None);
}

#[test]
fn the_audit_never_holds_a_url_or_credentials() {
    let rig = Rig::new();
    let one = rig.round(1);
    let run = run_of(&rig, &[&one]);
    super::super::worktree_tests::raw(&rig.project, &["remote", "set-url", "origin", "https://user:hunter2@example.invalid/x.git"]);
    let (entries, lines) = prepare(&run, &on(), seam(&rig).as_ref());
    assert_eq!(entries[0].state, PushState::Refused);
    let text = serde_json::to_string(&(entries, lines.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>())).unwrap();
    assert!(!text.contains("hunter2") && !text.contains("user:"), "{text}");
}

/// Only the owner's route answers a push: the engine's `answer_push` is called from `kagentd/src/runs/push.rs` alone, and the decision
/// from the engine alone. No tool, task, bot, rule or agent route reaches either (workflows.md section 30.8).
#[test]
fn only_the_owners_route_answers_a_push() {
    let root = std::fs::canonicalize(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    let mut files = Vec::new();
    crate::gitsafe::tests::walk(&root.join("crates"), &mut files);
    let mut callers: Vec<(String, &str)> = Vec::new();
    for p in &files {
        let rel = p.strip_prefix(&root).unwrap().to_string_lossy().to_string();
        if crate::gitsafe::tests::is_test_file(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(p).unwrap_or_default();
        for w in [".answer_push(", "push_step::answer(", ".answer_pull(", "forge::answer("] {
            if text.contains(w) {
                callers.push((rel.clone(), w));
            }
        }
    }
    callers.sort();
    let allowed = ["crates/kagent-core/src/workflow/push_run.rs", "crates/kagent-core/src/workflow/pull_run.rs", "crates/kagentd/src/runs/push.rs"];
    assert!(callers.iter().all(|(f, _)| allowed.contains(&f.as_str())), "{callers:?}");
    assert!(callers.iter().any(|(f, w)| f == "crates/kagentd/src/runs/push.rs" && *w == ".answer_push("), "{callers:?}");
}

/// Security review 5: the remote's words stay on the card; the audit holds a fixed code.
#[test]
fn the_audit_holds_a_fixed_code_never_the_remotes_words() {
    let rig = Rig::new();
    let one = rig.round(1);
    let hook = std::path::Path::new(&rig.remote).join("hooks/pre-receive");
    std::fs::write(&hook, "#!/bin/sh\necho 'SECRET-WORDS from the remote' >&2\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut run = run_of(&rig, &[&one]);
    run.pushes = prepare(&run, &on(), seam(&rig).as_ref()).0;
    let fp = run.pushes[0].fingerprint.clone();
    let (a, lines) = answer(&run, "T1", &fp, true, &on(), seam(&rig).as_ref()).unwrap();
    let e = done(a);
    assert_eq!(e.state, PushState::Failed);
    let last = &lines.last().unwrap().1["push"];
    assert_eq!((last["state"].as_str(), last["code"].as_str()), (Some("failed"), Some("rejected")), "{last}");
    let text = serde_json::to_string(&lines.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>()).unwrap();
    assert!(!text.contains("reason") && !text.contains("declined") && !text.contains("SECRET"), "{text}");
}

/// Second security review 2: a failed card guards (and may push) for a day after it failed or was reopened, then neither.
#[test]
fn a_failed_card_guards_for_a_day_then_waits_to_be_reopened() {
    let rig = Rig::new();
    let one = rig.round(1);
    let run = run_of(&rig, &[&one]);
    let mut e = prepare(&run, &on(), seam(&rig).as_ref()).0.remove(0);
    let now = Utc::now();
    assert!(waits(&e, now) && !stale(&e, now), "asking");
    e.state = PushState::Failed;
    e.failed_at = Some(now - chrono::Duration::hours(23));
    assert!(waits(&e, now) && !stale(&e, now));
    e.failed_at = Some(now - chrono::Duration::hours(25));
    assert!(!waits(&e, now) && stale(&e, now));
    e.failed_at = None;
    assert!(stale(&e, now), "no time recorded: old");
    let mut r = run.clone();
    r.pushes = vec![e];
    assert!(answer(&r, "T1", "x", true, &on(), seam(&rig).as_ref()).unwrap_err().contains("reopen its card"));
    assert_eq!(rig.remote_tip(), None);
}
