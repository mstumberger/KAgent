use super::*;
use crate::workflow::roles;
use crate::workflow::shipped;

fn definition() -> Definition {
    shipped::all(&|_, _| true).into_iter().find(|d| d.name == "plan-implement-review").expect("a shipped definition")
}

fn pins_of(def: &Definition, profiles: Vec<PinnedProfile>) -> Pins {
    Pins { version: PINS_VERSION, engine: "test".into(), definition_hash: hash_of(def), checks_hash: hash_of(&def.checks), profiles, models: models_of(def, &|_| String::new()), rerun_of: None }
}

#[test]
fn the_hash_follows_the_content_and_nothing_else() {
    let def = definition();
    assert_eq!(hash_of(&def), hash_of(&def.clone()));
    assert_eq!(hash_of(&def).len(), 64);
    let mut other = def.clone();
    other.description.push('!');
    assert_ne!(hash_of(&def), hash_of(&other));
    assert_eq!(short(&hash_of(&def)).len(), 12);
}

#[test]
fn a_profile_with_a_secret_is_pinned_by_its_hash_only() {
    let mut p = roles::profile("implementer").unwrap();
    let plain = PinnedProfile::of_subagent("implementer", Some(&p));
    assert!(plain.subagent.is_some() && plain.withheld.is_none() && plain.intact());
    p.prompt.push_str(" Use the key sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789ABCDEF to call the service.");
    let secret = PinnedProfile::of_subagent("implementer", Some(&p));
    assert!(secret.subagent.is_none(), "the prompt is not recorded");
    assert!(secret.withheld.as_deref().unwrap().contains("only its hash is recorded"));
    assert!(!serde_json::to_string(&secret).unwrap().contains("sk-ant"), "the secret is nowhere in what is written");
    assert_eq!(secret.hash, hash_of(&p));
}

#[test]
fn a_missing_profile_is_recorded_as_missing() {
    let p = PinnedProfile::of_subagent("gone", None);
    assert!(p.withheld.is_some() && !p.intact());
}

#[test]
fn pins_are_unusable_when_anything_recorded_was_changed_or_not_recorded() {
    let def = definition();
    let good = PinnedProfile::of_subagent("implementer", roles::profile("implementer").as_ref());
    let pins = pins_of(&def, vec![good.clone()]);
    assert_eq!(pins.unusable(&def), None);
    // The definition was edited.
    let mut edited = def.clone();
    edited.description.push('x');
    assert!(pins.unusable(&edited).unwrap().contains("definition"));
    // The checks were edited.
    let mut checked = def.clone();
    checked.checks.clear();
    let mut with = pins.clone();
    with.checks_hash = "0".repeat(64);
    assert!(with.unusable(&checked).unwrap().contains("checks"));
    // A recorded prompt was edited by hand.
    let mut tampered = pins.clone();
    tampered.profiles[0].subagent.as_mut().unwrap().prompt.push_str(" and also");
    assert!(tampered.unusable(&def).unwrap().contains("does not match its hash"));
    // A profile that was not recorded.
    let mut withheld = pins.clone();
    withheld.profiles.push(PinnedProfile::of_subagent("gone", None));
    assert!(withheld.unusable(&def).unwrap().contains("'gone'"));
    // Another version.
    let mut old = pins;
    old.version = 99;
    assert!(old.unusable(&def).unwrap().contains("version 99"));
}

#[test]
fn the_workers_and_models_of_a_definition_are_listed_once_each() {
    let def = definition();
    let workers = workers_of(&def);
    assert!(workers.iter().any(|w| w.profile == "planner") && workers.iter().any(|w| w.profile == "reviewer"));
    assert_eq!(workers.len(), { let mut w = workers.clone(); w.dedup(); w.len() });
    let models = models_of(&def, &|w| format!("from-profile::{}", w.profile));
    assert!(models.iter().any(|m| m.who == "planner" && m.model == "from-profile::planner"));
    let pins = pins_of(&def, vec![]);
    assert!(pins.model_refs().iter().all(|(_, m)| !m.is_empty()));
}
