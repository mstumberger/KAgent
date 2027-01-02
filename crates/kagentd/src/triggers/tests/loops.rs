//! No loop of run triggers by name (triggers.md section 2, rule 10).

use super::*;
use crate::triggers::store::{TriggerError, TriggerStore};

fn link(name: &str, from: &[&str], to: &str) -> Trigger {
    let source = Source::Run { workflows: from.iter().map(|w| w.to_string()).collect(), outcomes: vec![Outcome::Done], project: None };
    Trigger { name: name.into(), workflow: to.into(), ..trigger(source) }
}

fn says(r: Result<Trigger, TriggerError>) -> String {
    match r {
        Err(TriggerError::Invalid(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_loop_by_name_is_refused_when_it_is_made_or_changed() {
    let rig = Rig::new();
    let store = TriggerStore::load(rig.file(), key());
    // A retry of a workflow by itself is no loop, made or changed.
    let retry = store.create(link("self", &["a"], "a")).unwrap();
    store.update(&retry.id, |t| Ok(Trigger { goal: "Once more.".into(), ..t.clone() })).unwrap();
    let ab = store.create(link("ab", &["a"], "b")).unwrap();
    let why = says(store.create(link("ba", &["x", "b"], "a")));
    assert!(why.starts_with("source.workflows: this makes a loop") && why.contains("(a -> b -> a)"), "{why}");
    let bc = store.create(link("bc", &["b"], "c")).unwrap();
    assert!(says(store.create(link("ca", &["c"], "a"))).contains("(a -> b -> c -> a)"));
    // A change of the source or of the workflow is a new wire; the other one stays as it was.
    let turned = says(store.update(&bc.id, |t| Ok(Trigger { workflow: "a".into(), ..t.clone() })).map(|(_, t)| t));
    assert!(turned.contains("(a -> b -> a)"), "{turned}");
    assert_eq!(store.get(&bc.id).unwrap().workflow, "c");
    // A switch and a changed goal check nothing new; without the other half there is no loop.
    store.update(&ab.id, |t| Ok(Trigger { enabled: true, goal: "Again.".into(), ..t.clone() })).unwrap();
    store.remove(&ab.id).unwrap();
    store.create(link("ca", &["c"], "a")).unwrap();
}

#[test]
fn any_workflow_and_another_folder_are_no_loop() {
    let rig = Rig::new();
    let store = TriggerStore::load(rig.file(), key());
    store.create(link("any", &[], "a")).unwrap();
    store.create(link("ab", &["a"], "b")).unwrap();
    // The run `ab` starts is in /tmp, so a trigger that watches only another folder never sees it.
    let other = Source::Run { workflows: vec!["b".into()], outcomes: vec![Outcome::Done], project: Some("/srv".into()) };
    store.create(Trigger { name: "far".into(), workflow: "a".into(), ..trigger(other) }).unwrap();
}
