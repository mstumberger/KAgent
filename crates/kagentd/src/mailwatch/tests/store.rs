use super::{seal, signed, watch};
use crate::mailwatch::store::WatchStore;
use crate::mailwatch::{Sender, Watch};

fn stored(watches: &[Watch]) -> (tempfile::TempDir, WatchStore) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mail-watch.json");
    std::fs::write(&path, serde_json::to_vec(&serde_json::json!({ "watches": watches })).unwrap()).unwrap();
    let store = WatchStore::load(path, &seal());
    (dir, store)
}

#[test]
fn a_signed_watch_that_is_on_and_has_a_model_runs() {
    let (_dir, store) = stored(&[watch()]);
    assert_eq!(store.on().len(), 1);
    let (_dir, store) = stored(&[signed(Watch { model: None, ..watch() })]);
    assert_eq!((store.list().len(), store.on().len()), (1, 0));
    let (_dir, store) = stored(&[signed(Watch { enabled: false, ..watch() })]);
    assert_eq!(store.on().len(), 0);
}

#[test]
fn no_file_is_no_watch() {
    let dir = tempfile::tempdir().unwrap();
    assert!(WatchStore::load(dir.path().join("mail-watch.json"), &seal()).list().is_empty());
}

#[test]
fn a_watch_that_was_changed_after_it_was_signed_is_off() {
    let mut changed = watch();
    changed.senders.push(Sender { address: "mallory@evil.example".into(), tools: vec![] });
    let (_dir, store) = stored(&[changed]);
    assert!(store.on().is_empty());
    let kept = &store.list()[0];
    assert!(!kept.enabled && kept.problem.as_deref().is_some_and(|p| p.contains("signature")));
    // Signed with another key, or not at all.
    let (_dir, store) = stored(&[Watch { mac: "00".repeat(32), ..watch() }, Watch { id: "mw_0000abce".into(), name: "other".into(), mac: String::new(), ..watch() }]);
    assert!(store.on().is_empty());
}

#[test]
fn a_file_that_breaks_a_rule_is_not_used_at_all() {
    let good = watch();
    let mut unknown_tool = good.clone();
    unknown_tool.senders[0].tools = vec!["shell".into()];
    let mut wrong_port = good.clone();
    wrong_port.account.port = 143;
    let mut address_literal = good.clone();
    address_literal.account.host = "10.0.0.5".into();
    let mut pattern = good.clone();
    pattern.senders[0].address = "@example.org".into();
    let six: Vec<Watch> = (0..6).map(|i| signed(Watch { id: format!("mw_0000000{i}"), name: format!("w{i}"), ..good.clone() })).collect();
    for bad in [vec![signed(unknown_tool)], vec![signed(wrong_port)], vec![signed(address_literal)], vec![signed(pattern)], vec![good.clone(), good.clone()], vec![Watch { id: "mw_../x".into(), ..good.clone() }], six] {
        let (_dir, store) = stored(&bad);
        assert!(store.list().is_empty());
    }
}

#[test]
fn an_unknown_field_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mail-watch.json");
    let mut value = serde_json::to_value(watch()).unwrap();
    value["account"]["starttls"] = true.into();
    std::fs::write(&path, serde_json::to_vec(&serde_json::json!({ "watches": [value] })).unwrap()).unwrap();
    assert!(WatchStore::load(path, &seal()).list().is_empty());
}
