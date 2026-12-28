use super::*;
use crate::workflow::roles;
use crate::workflow::shipped;

fn definition() -> Definition {
    shipped::all(&|_, _| true).into_iter().find(|d| d.name == "plan-implement-review").expect("a shipped definition")
}

fn pins_of(def: &Definition, profiles: Vec<PinnedProfile>) -> Pins {
    Pins { version: PINS_VERSION, engine: "test".into(), definition_hash: hash_of(def), checks_hash: hash_of(&def.checks), profiles, models: models_of(def, &|_| String::new()), rerun_of: None, mac: String::new() }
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

#[test]
fn a_subagent_worker_takes_only_the_prompt_and_the_model_from_the_pin() {
    let was = Profile { name: "w".into(), description: "was".into(), model: "p::old".into(), tool_groups: vec!["files".into(), "shell".into()], max_iterations: 60, prompt: "OLD PROMPT".into(), read_only: false, output: None };
    let pins = pins_of(&definition(), vec![PinnedProfile::of_subagent("w", Some(&was))]);
    let today = Profile { name: "w".into(), description: "today".into(), model: "p::new".into(), tool_groups: vec!["files".into()], max_iterations: 5, prompt: "NEW PROMPT".into(), read_only: true, output: None };
    let got = pins.subagent_today(today.clone());
    assert_eq!((got.prompt.as_str(), got.model.as_str()), ("OLD PROMPT", "p::old"), "the record's");
    assert_eq!((got.tool_groups, got.max_iterations, got.read_only, got.description.as_str(), got.name.as_str()), (vec!["files".to_string()], 5, true, "today", "w"), "today's");
    // A profile the record has nothing for, or whose content was withheld, is today's as a whole.
    assert_eq!(pins_of(&definition(), vec![]).subagent_today(today.clone()), today);
    let secret = Profile { prompt: "key sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789ABCDEF".into(), ..was };
    assert_eq!(pins_of(&definition(), vec![PinnedProfile::of_subagent("w", Some(&secret))]).subagent_today(today.clone()), today);
}

#[test]
fn a_coder_takes_only_the_model_from_the_pin() {
    use crate::agent::children::{CoderMode, CoderTool};
    let was = CoderProfile { name: "c".into(), description: "was".into(), tool: CoderTool::Claude, mode: CoderMode::Edit, model: "m-old".into(), skip_permissions: false };
    let pins = pins_of(&definition(), vec![PinnedProfile::of_coder("c", Some(&was))]);
    let today = CoderProfile { name: "c".into(), description: "today".into(), tool: CoderTool::Codex, mode: CoderMode::Plan, model: "m-new".into(), skip_permissions: true };
    let got = pins.coder_today(today.clone());
    assert_eq!(got.model, "m-old");
    assert_eq!((got.tool, got.mode, got.skip_permissions, got.description.as_str()), (CoderTool::Codex, CoderMode::Plan, true, "today"));
}

#[test]
fn a_secret_in_any_text_field_of_a_coder_profile_keeps_its_content_out_of_the_record() {
    use crate::agent::children::{CoderMode, CoderTool};
    let key = "sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789ABCDEF";
    let base = CoderProfile { name: "c".into(), description: String::new(), tool: CoderTool::Claude, mode: CoderMode::Edit, model: String::new(), skip_permissions: false };
    for p in [CoderProfile { description: format!("uses {key}"), ..base.clone() }, CoderProfile { model: key.into(), ..base.clone() }, CoderProfile { name: key.into(), ..base.clone() }] {
        let pin = PinnedProfile::of_coder("c", Some(&p));
        assert!(pin.coder.is_none() && pin.withheld.is_some(), "{p:?}");
        assert!(!serde_json::to_string(&pin).unwrap().contains("sk-ant"), "the secret is nowhere in what is written");
        assert_eq!(pin.hash, hash_of(&p));
    }
    assert!(PinnedProfile::of_coder("c", Some(&base)).coder.is_some());
}

#[test]
fn the_signature_is_a_real_hmac_and_follows_the_run_and_the_key() {
    // RFC 4231, test case 2.
    assert_eq!(hmac_hex(b"Jefe", b"what do ya want for nothing?"), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    let def = definition();
    let run = Signed { id: "run_a", workflow: "w", project: "/p", goal: "g" };
    let mut pins = pins_of(&def, vec![]);
    assert!(pins.verify(Some(b"k"), &run).unwrap_err().contains("not signed"));
    pins.sign(b"k", &run);
    assert_eq!(pins.verify(Some(b"k"), &run), Ok(()));
    assert!(pins.verify(Some(b"other"), &run).unwrap_err().contains("signature"));
    assert!(pins.verify(None, &run).unwrap_err().contains("no key"));
    assert!(pins.verify(Some(b"k"), &Signed { goal: "g2", ..run }).is_err(), "the goal is covered");
    let mut edited = pins.clone();
    edited.engine.push('!');
    assert!(edited.verify(Some(b"k"), &Signed { id: "run_a", workflow: "w", project: "/p", goal: "g" }).is_err(), "the pins are covered");
    // Long keys are hashed first, as the RFC says.
    assert_eq!(hmac_hex(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First"), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
}
