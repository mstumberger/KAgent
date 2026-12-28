use super::*;
use crate::triggers::store::{TriggerError, TriggerStore};

#[test]
fn a_new_trigger_is_off() {
    let rig = Rig::new();
    let store = TriggerStore::load(rig.file(), key());
    let made = store.create(Trigger { enabled: true, id: "trg_mine".into(), ..trigger(github()) }).unwrap();
    assert!(!made.enabled && made.id != "trg_mine" && made.id.starts_with("trg_"), "whatever was asked: {made:?}");
    let again = TriggerStore::load(rig.file(), key());
    assert_eq!(again.list(), [made]);
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(rig.file()).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn what_a_trigger_may_hold_is_checked_and_the_error_names_the_field() {
    let rig = Rig::new();
    let store = TriggerStore::load(rig.file(), key());
    let with = |f: &dyn Fn(&mut serde_json::Value)| {
        let mut v = serde_json::to_value(trigger(github())).unwrap();
        f(&mut v);
        serde_json::from_value::<Trigger>(v).map_err(|e| e.to_string()).and_then(|t| store.create(t).map_err(|e| e.to_string()))
    };
    type Change = &'static dyn Fn(&mut serde_json::Value);
    let bad: [(Change, &str); 13] = [
        (&|v| v["name"] = "Two words".into(), "name"),
        (&|v| v["goal"] = " ".into(), "goal"),
        (&|v| v["project"] = "here".into(), "project"),
        (&|v| v["source"]["repositories"] = serde_json::json!([]), "source.repositories"),
        (&|v| v["source"]["repositories"] = serde_json::json!(["--jq/x"]), "GitHub name"),
        (&|v| v["source"]["events"] = serde_json::json!([]), "source.events"),
        (&|v| v["source"]["events"] = serde_json::json!(["comment"]), "unknown variant"),
        (&|v| v["source"]["pollMinutes"] = 1.into(), "source.pollMinutes"),
        (&|v| v["source"]["branches"] = serde_json::json!(["a..b"]), "source.branches"),
        (&|v| v["source"]["command"] = "id".into(), "unknown field"),
        (&|v| v["autoApprove"] = true.into(), "unknown field"),
        (&|v| v["policy"]["maxPerDay"] = 0.into(), "policy.maxPerDay"),
        (&|v| v["policy"]["cooldownSec"] = 700_000.into(), "cooldownSec"),
    ];
    for (change, names) in bad {
        let err = with(change).unwrap_err();
        assert!(err.contains(names), "{names}: {err}");
    }
    with(&|_| {}).unwrap();
    assert!(matches!(store.create(trigger(github())), Err(TriggerError::Conflict(_))), "a name is taken once");
}

#[test]
fn a_file_that_cannot_be_used_fires_nothing_and_is_not_overwritten() {
    let ok = serde_json::to_value(Trigger { id: "trg_0123abcd".into(), enabled: true, ..trigger(github()) }).unwrap();
    let mut path_id = ok.clone();
    path_id["id"] = "../../x".into();
    let mut no_goal = ok.clone();
    no_goal["goal"] = "".into();
    let files = ["{".to_string(), serde_json::json!({"triggers": [path_id]}).to_string(), serde_json::json!({"triggers": [ok, no_goal]}).to_string(), serde_json::json!({"triggers": [ok, ok]}).to_string()];
    for text in files {
        let rig = Rig::new();
        std::fs::create_dir_all(rig.file().parent().unwrap()).unwrap();
        std::fs::write(rig.file(), &text).unwrap();
        let store = TriggerStore::load(rig.file(), key());
        assert!(store.list().is_empty() && store.problem().is_some(), "{text}");
        assert!(matches!(store.create(trigger(github())), Err(TriggerError::Conflict(_))));
        assert_eq!(std::fs::read_to_string(rig.file()).unwrap(), text);
    }
}

#[test]
fn there_are_at_most_fifty_triggers() {
    let rig = Rig::new();
    let store = TriggerStore::load(rig.file(), key());
    let made: Vec<Trigger> = (0..50).map(|n| store.create(Trigger { name: format!("t{n}"), ..trigger(github()) }).unwrap()).collect();
    let one_more = Trigger { name: "one-more".into(), ..trigger(github()) };
    assert!(matches!(store.create(one_more.clone()), Err(TriggerError::Conflict(why)) if why.contains("50 triggers")));
    assert_eq!(TriggerStore::load(rig.file(), key()).list().len(), 50);
    store.remove(&made[0].id).unwrap();
    store.create(one_more).unwrap();
}
