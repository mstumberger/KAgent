use super::*;
use crate::workflow::model::{Round, Task};

fn must(file: &str, what: &str) -> Finding {
    Finding { by: FindingBy::Reviewer, ..Finding::engine(file.into(), 0, what.into(), "y".into()) }
}

fn task_with(rounds: Vec<Vec<Finding>>) -> Task {
    let mut t = Task::new("T1", "t");
    for (i, mut f) in rounds.into_iter().enumerate() {
        assign_ids(&t, &mut f);
        t.rounds.push(Round { findings: f, verdict: Some(Verdict::Changes), ..Round::new(i as u32 + 1, String::new()) });
    }
    t
}

#[test]
fn ids_go_on_from_the_highest_of_the_task() {
    let t = task_with(vec![vec![must("a.rs", "one"), must("b.rs", "two")]]);
    let ids: Vec<&str> = t.rounds[0].findings.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["f1", "f2"]);
    let mut more = vec![must("c.rs", "three")];
    assign_ids(&t, &mut more);
    assert_eq!(more[0].id, "f3");
}

#[test]
fn answered_findings_are_not_open_and_declined_ones_are_resolved() {
    let mut t = task_with(vec![vec![must("a.rs", "the loop has no limit"), must("b.rs", "rename the cache")]]);
    assert_eq!(open(&t).len(), 2);
    record_answers(&mut t, &[("f1".into(), AnswerKind::Fixed, "limited to 3".into()), ("f2".into(), AnswerKind::Declined, "naming preference".into())], 2);
    assert!(open(&t).is_empty());
    assert_eq!(verdict(&t), Verdict::Pass);
    assert_eq!(state_word(&t.rounds[0].findings[1]), "declined (resolved)");
}

#[test]
fn a_repeat_of_a_declined_finding_is_held_without_evidence() {
    let mut t = task_with(vec![vec![must("b.rs", "rename the cache to store")]]);
    record_answers(&mut t, &[("f1".into(), AnswerKind::Declined, "naming preference".into())], 2);
    // By content: the same file, the same words.
    let mut new = vec![must("b.rs", "The cache should be renamed to store")];
    new[0].what = "rename the cache to store, please".into();
    let reopened = judge(&t, &mut new, &Verifiable::default());
    assert!(reopened.is_empty());
    assert_eq!((new[0].repeats.as_deref(), new[0].held.is_some()), (Some("f1"), true));
    // By its own word, with a claim that is not evidence.
    let mut said = vec![Finding { repeats: Some("f1".into()), evidence: Some(Evidence { check: Some("unit".into()), call: None }), ..must("x.rs", "other words entirely") }];
    judge(&t, &mut said, &Verifiable::default());
    assert!(said[0].held.is_some(), "a check that did not fail is no evidence");
    // With a check KAgent ran that failed: open, and f1 is marked reopened.
    let proof = Verifiable { failed_checks: ["unit".to_string()].into(), failed_calls: Default::default() };
    let mut backed = vec![Finding { repeats: Some("f1".into()), evidence: Some(Evidence { check: Some("unit".into()), call: None }), ..must("b.rs", "x") }];
    assert_eq!(judge(&t, &mut backed, &proof), ["f1"]);
    assert!(backed[0].held.is_none());
    // A call of the reviewer's own session that failed is evidence too.
    let proof = Verifiable { failed_checks: Default::default(), failed_calls: ["c7".to_string()].into() };
    let mut call = vec![Finding { repeats: Some("f1".into()), evidence: Some(Evidence { check: None, call: Some("c7".into()) }), ..must("b.rs", "x") }];
    assert_eq!(judge(&t, &mut call, &proof), ["f1"]);
}

#[test]
fn a_held_repeat_is_not_open_so_the_engine_passes() {
    let mut t = task_with(vec![vec![must("b.rs", "rename the cache to store")]]);
    record_answers(&mut t, &[("f1".into(), AnswerKind::Declined, "naming".into())], 2);
    let mut new = vec![must("b.rs", "rename the cache to store")];
    judge(&t, &mut new, &Verifiable::default());
    assign_ids(&t, &mut new);
    t.rounds.push(Round { findings: new, ..Round::new(2, String::new()) });
    assert_eq!((open(&t).len(), verdict(&t)), (0, Verdict::Pass));
}

#[test]
fn an_engine_finding_is_never_held() {
    let mut t = task_with(vec![vec![must("b.rs", "the check unit failed")]]);
    record_answers(&mut t, &[("f1".into(), AnswerKind::Declined, "flaky".into())], 2);
    let mut new = vec![Finding::engine("b.rs".into(), 0, "the check unit failed".into(), String::new())];
    judge(&t, &mut new, &Verifiable::default());
    assert!(new[0].held.is_none());
}

#[test]
fn the_owner_reopens_only_a_declined_finding() {
    let mut t = task_with(vec![vec![must("a.rs", "one"), must("b.rs", "two")]]);
    record_answers(&mut t, &[("f1".into(), AnswerKind::Fixed, "done".into()), ("f2".into(), AnswerKind::Declined, "out of scope".into())], 2);
    assert!(reopen(&mut t, "f1", Utc::now()).unwrap_err().contains("not declined"));
    assert!(reopen(&mut t, "f9", Utc::now()).unwrap_err().contains("no finding"));
    reopen(&mut t, "f2", Utc::now()).unwrap();
    let f2 = &t.rounds[0].findings[1];
    assert_eq!((f2.answer.is_none(), f2.earlier.len(), state_word(f2)), (true, 1, "reopened"));
    assert_eq!(open(&t).iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["f2"]);
    // Answered again, it is closed again.
    record_answers(&mut t, &[("f2".into(), AnswerKind::Fixed, "moved it".into())], 3);
    assert!(open(&t).is_empty());
}

#[test]
fn findings_of_an_old_run_keep_the_old_rule() {
    let mut t = Task::new("T1", "t");
    let old = Finding { id: String::new(), ..must("a.rs", "w") };
    t.rounds.push(Round { findings: vec![old], ..Round::new(1, String::new()) });
    assert_eq!(open(&t).len(), 1);
    t.rounds.push(Round::new(2, String::new()));
    assert!(open(&t).is_empty(), "only the last round's musts, as before");
}
