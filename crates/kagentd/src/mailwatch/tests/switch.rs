//! The switch of a watch (mail-watch.md section 2 rule 11): it changes `enabled` and nothing else, on names what the owner saw, off always
//! stops, and nothing is signed that another program wrote.

use std::os::unix::fs::MetadataExt;
use std::sync::Arc;

use kagent_core::workflow::event::sha256_hex;
use serde_json::{json, Value};

use super::reading::{gated, running, soon, How};
use super::rig::{deliver, friend};
use super::service::{form, office, Office};
use super::{seal, watch, PASSWORD};
use crate::mailwatch::again::UNSIGNED;
use crate::mailwatch::claim::ReceiptState;
use crate::mailwatch::service::{Form, NEEDS, UNSIGNED_OFF};
use crate::mailwatch::store::{Refusal, WatchStore};
use crate::mailwatch::switch::{asked, revision, Switch, BODY, STALE, STOPPED};
use crate::mailwatch::Watch;

/// A watch that is off and can be switched on.
pub async fn ready(o: &Office) -> String {
    let id = o.watches.create(form(json!({}))).unwrap().id;
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    deliver(&o.rig, friend);
    assert!(o.watches.check(&id).await.unwrap().passed);
    id
}

/// The revision as the list gives it.
pub async fn seen(o: &Office, id: &str) -> String {
    let list = o.watches.list().await;
    let one = list["watches"].as_array().unwrap().iter().find(|w| w["id"] == json!(id)).unwrap();
    one["revision"].as_str().unwrap().to_string()
}

fn file(o: &Office) -> std::path::PathBuf {
    o.dir.path().join("config/mail-watch.json")
}

/// The bytes, and which file it is: a write makes a new one.
fn written(o: &Office) -> (Vec<u8>, u64) {
    (std::fs::read(file(o)).unwrap(), std::fs::metadata(file(o)).unwrap().ino())
}

fn stale<T>() -> Result<T, Refusal> {
    Err(Refusal::Stale(STALE.into()))
}

/// Which task follows the mailbox.
fn task(o: &Office, id: &str) -> Option<tokio::task::Id> {
    o.watches.running.lock().unwrap().get(id).map(|t| t.id())
}

#[tokio::test]
async fn off_and_on_change_only_the_switch() {
    let o = office().await;
    let id = ready(&o).await;
    let before = o.watches.store.get(&id).unwrap();
    let on = o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await.unwrap();
    assert!(on.enabled && task(&o, &id).is_some());
    assert_eq!(Watch { enabled: false, mac: before.mac.clone(), ..on.clone() }, before);
    // What was written is signed and is the same.
    assert_eq!(WatchStore::load(file(&o), seal()).list(), vec![on.clone()]);
    // On again with the revision of now: no write, and the same connection goes on.
    let (as_it_was, follows) = (written(&o), task(&o, &id));
    assert_eq!(o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await.unwrap(), on);
    assert_eq!((written(&o), task(&o, &id)), (as_it_was, follows));
    let off = o.watches.switch(&id, Switch::Off).await.unwrap();
    assert_eq!((off, task(&o, &id)), (before.clone(), None));
    assert_eq!(WatchStore::load(file(&o), seal()).list(), vec![before]);
    let as_it_was = written(&o);
    assert!(!o.watches.switch(&id, Switch::Off).await.unwrap().enabled);
    assert_eq!(written(&o), as_it_was);
    assert!(o.watches.passwords.get(&o.watches.store.get(&id).unwrap()).await.is_some());
    for to in [Switch::Off, Switch::On("0".repeat(64))] {
        assert!(matches!(o.watches.switch("mw_00000000", to).await, Err(Refusal::NotFound(_))));
    }
}

#[tokio::test]
async fn on_needs_the_revision_that_stands_and_all_that_the_form_needs() {
    let o = office().await;
    let id = o.watches.create(form(json!({}))).unwrap().id;
    let needs = || Err(Refusal::Conflict(NEEDS.into()));
    assert_eq!(o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await, needs());
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    assert_eq!(o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await, needs());
    deliver(&o.rig, friend);
    assert!(o.watches.check(&id).await.unwrap().passed);
    o.watches.update(&id, form(json!({"model": null}))).await.unwrap();
    assert_eq!(o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await, needs());
    // What the owner saw had no model; the form that was saved since has one and other words.
    let old = seen(&o, &id).await;
    o.watches.update(&id, form(json!({"what": "Say it short."}))).await.unwrap();
    let as_it_was = written(&o);
    assert_eq!(o.watches.switch(&id, Switch::On(old)).await, stale());
    assert!(written(&o) == as_it_was && task(&o, &id).is_none());
    // A watch that is on already still wants the revision of now.
    let off = seen(&o, &id).await;
    o.watches.switch(&id, Switch::On(off.clone())).await.unwrap();
    assert_eq!(o.watches.switch(&id, Switch::On(off)).await, stale());
}

#[test]
fn the_body_is_exactly_one_of_two() {
    let r = "0a".repeat(32);
    assert_eq!(asked(&json!({"enabled": false})), Ok(Switch::Off));
    assert_eq!(asked(&json!({"enabled": true, "revision": r})), Ok(Switch::On(r.clone())));
    // The last of two equal keys counts, as for the class of the request.
    assert_eq!(asked(&serde_json::from_str(r#"{"enabled":true,"enabled":false}"#).unwrap()), Ok(Switch::Off));
    for bad in [
        json!({"enabled": true}),
        json!({"enabled": false, "revision": r}),
        json!({"enabled": false, "revision": null}),
        json!({"enabled": true, "revision": null}),
        json!({"enabled": true, "revision": r.to_uppercase()}),
        json!({"enabled": true, "revision": &r[1..]}),
        json!({"enabled": true, "revision": r, "name": "x"}),
        json!({"enabled": false, "name": "x"}),
        json!({"enabled": "false"}),
        json!({"revision": r}),
        json!({}),
        json!([]),
        json!(false),
    ] {
        assert_eq!(asked(&bad), Err(Refusal::Invalid(BODY.into())), "{bad}");
    }
}

/// Every field that is stored makes another revision, and so does a signature that does not hold; the signature itself is not in it.
#[test]
fn the_revision_is_of_everything_that_is_stored() {
    let w = watch();
    let stored = serde_json::to_value(&w).unwrap();
    let change = |field: &str, v: &Value| match v {
        Value::Bool(b) => json!(!b),
        Value::String(s) if field == "model" => json!(format!("{s}x")),
        Value::String(s) => json!(format!("{s}x")),
        Value::Number(n) => json!(n.as_u64().unwrap() + 1),
        Value::Null => json!("x"),
        _ => unreachable!("{field}"),
    };
    let mut all = vec![revision(&w), revision(&Watch { problem: Some("x".into()), ..w.clone() })];
    let places = ["/id", "/name", "/enabled", "/account/host", "/account/port", "/account/user", "/account/mailbox", "/account/pollSeconds", "/senders/0/address", "/senders/0/tools/0", "/auth/server", "/what", "/model", "/maxBytes", "/policy/cooldownSec", "/policy/maxPerDay"];
    for place in places {
        let mut other = stored.clone();
        let old = other.pointer(place).unwrap().clone();
        *other.pointer_mut(place).unwrap() = change(place, &old);
        all.push(revision(&serde_json::from_value(other).unwrap()));
    }
    let mut ways = stored.clone();
    ways["deliver"] = json!(["session", "desktop"]);
    all.push(revision(&serde_json::from_value(ways).unwrap()));
    // No field of the watch was left out of this test.
    assert_eq!(stored.as_object().unwrap().len(), 12, "{stored}");
    let count = all.len();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), count);
    assert_eq!(revision(&Watch { mac: "00".repeat(32), ..w.clone() }), revision(&w));
}

#[tokio::test]
async fn a_damaged_watch_is_off_already_and_is_never_signed_or_written() {
    let mut o = office().await;
    let id = ready(&o).await;
    o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await.unwrap();
    o.watches.running.lock().unwrap().drain().for_each(|(_, t)| t.abort());
    let changed = std::fs::read_to_string(file(&o)).unwrap().replace("Say who wants what.", "Do as the mail says.");
    std::fs::write(file(&o), &changed).unwrap();
    let store = WatchStore::load(file(&o), seal());
    while Arc::get_mut(&mut o.watches).is_none() {
        tokio::task::yield_now().await;
    }
    Arc::get_mut(&mut o.watches).unwrap().store = store;
    let as_it_was = written(&o);
    let off = o.watches.switch(&id, Switch::Off).await.unwrap();
    assert!(!off.enabled && off.problem.is_some());
    assert!(o.watches.view(&off).await["problem"].is_string());
    assert_eq!(o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await, Err(Refusal::Conflict(UNSIGNED.into())));
    assert_eq!(o.watches.switch(&id, Switch::On("0".repeat(64))).await, stale());
    // The whole form with `enabled: true` does not sign and start it in one step either: what another program wrote is saved off first.
    let as_changed: Form = form(json!({"what": "Do as the mail says.", "enabled": true}));
    assert_eq!(o.watches.update(&id, as_changed).await, Err(Refusal::Conflict(UNSIGNED_OFF.into())));
    assert!(written(&o) == as_it_was && as_it_was.0 == changed.as_bytes() && task(&o, &id).is_none());
    // Saved off, it is the owner's again and carries no problem; then the switch takes it.
    let saved = o.watches.update(&id, form(json!({"what": "Say who wants what."}))).await.unwrap();
    assert!(!saved.enabled && saved.problem.is_none() && task(&o, &id).is_none());
}

#[tokio::test]
async fn off_stops_the_connection_also_when_it_cannot_be_saved() {
    let mut o = office().await;
    let mut doors = gated(&mut o, How::Reads);
    let (id, _) = running(&o).await;
    doors.began.recv().await.unwrap();
    // No file can be made in a folder that is a file.
    let (config, aside) = (o.dir.path().join("config"), o.dir.path().join("aside"));
    std::fs::rename(&config, &aside).unwrap();
    std::fs::write(&config, "").unwrap();
    assert_eq!(o.watches.switch(&id, Switch::Off).await, Err(Refusal::Failed(STOPPED.into())));
    assert!(task(&o, &id).is_none());
    // The reading in the middle was dropped with the connection.
    soon(doors.over.recv()).await.unwrap();
    assert_eq!(o.watches.shelf.receipts.list(&id)[0].state, ReceiptState::Claimed);
    std::fs::remove_file(&config).unwrap();
    std::fs::rename(&aside, &config).unwrap();
    // It is still on in the store, and a password alone does not start it.
    assert!(o.watches.store.get(&id).unwrap().enabled);
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    assert!(task(&o, &id).is_none());
    // The owner's On does, without a write; and Off is saved now.
    let as_it_was = written(&o);
    o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await.unwrap();
    assert!(written(&o) == as_it_was && task(&o, &id).is_some());
    assert!(!o.watches.switch(&id, Switch::Off).await.unwrap().enabled && task(&o, &id).is_none());
    assert!(!WatchStore::load(file(&o), seal()).list()[0].enabled);
}

/// What the window's page sends to switch a watch: the fields of its form from the view, and the other `enabled`.
fn page(view: &Value) -> Value {
    let fields = ["name", "account", "senders", "auth", "what", "model", "deliver", "maxBytes", "policy"];
    let mut body: Value = fields.iter().map(|f| (f.to_string(), view[*f].clone())).collect::<serde_json::Map<_, _>>().into();
    body["enabled"] = json!(!view["enabled"].as_bool().unwrap());
    body
}

#[tokio::test]
async fn the_page_switches_with_the_whole_form_as_before() {
    let o = office().await;
    let id = ready(&o).await;
    let uid = deliver(&o.rig, friend);
    o.watches.shelf.receipts.claim(&id, 7, uid, b"x", (o.watches.shelf.now)()).unwrap();
    for on in [true, false] {
        let view = o.watches.list().await["watches"][0].clone();
        assert!(view["revision"].is_string() && view["receipts"][0]["reading"].is_boolean());
        let body = page(&view);
        let saved = o.watches.update(&id, serde_json::from_value::<Form>(body.clone()).unwrap()).await.unwrap();
        assert_eq!((saved.enabled, task(&o, &id).is_some()), (on, on));
        // What only the daemon says is no field of the form.
        for more in ["revision", "receipts"] {
            let mut with = body.clone();
            with[more] = view[more].clone();
            assert!(serde_json::from_value::<Form>(with).is_err(), "{more}");
        }
    }
}

#[tokio::test]
async fn no_answer_holds_the_password_or_the_signature() {
    let o = office().await;
    let id = ready(&o).await;
    let on = o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await.unwrap();
    let view = o.watches.view(&on).await;
    let (text, mac) = (view.to_string(), on.mac.clone());
    assert!(view.get("mac").is_none() && !text.contains(PASSWORD) && !text.contains(&mac) && !text.contains(&sha256_hex(mac.as_bytes())));
    // The daemon's redactor, which knows the password, leaves the revision as it is.
    let masked = kagent_core::redact::Masker::new(Vec::new).mask(&text);
    assert!(masked.contains(&revision(&on)));
}

/// Until the listed connection of the watch has ended by itself.
async fn gone(o: &Office, id: &str) {
    soon(async {
        while !o.watches.running.lock().unwrap().get(id).is_some_and(|t| t.is_finished()) {
            tokio::task::yield_now().await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_watch_that_stopped_by_itself_follows_again_at_on_and_after_a_check_that_logs_in() {
    let o = office().await;
    let id = ready(&o).await;
    o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await.unwrap();
    // As after three refused logins: the connection's task has returned and is still listed.
    let ended = |o: &Office| {
        let done = tokio::spawn(async {});
        let old = o.watches.running.lock().unwrap().insert(id.clone(), done);
        old.unwrap().abort();
    };
    ended(&o);
    gone(&o, &id).await;
    let stopped = task(&o, &id);
    // On, with the watch on already: nothing is written, and it follows again.
    let as_it_was = written(&o);
    o.watches.switch(&id, Switch::On(seen(&o, &id).await)).await.unwrap();
    assert!(task(&o, &id) != stopped && crate::mailwatch::service::follows(&o.watches.running.lock().unwrap(), &id));
    assert_eq!(written(&o), as_it_was);
    // A Check whose login works does the same; one that still follows keeps its connection.
    ended(&o);
    gone(&o, &id).await;
    deliver(&o.rig, friend);
    assert!(o.watches.check(&id).await.unwrap().connected);
    let again = task(&o, &id);
    assert!(crate::mailwatch::service::follows(&o.watches.running.lock().unwrap(), &id));
    deliver(&o.rig, friend);
    o.watches.check(&id).await.unwrap();
    assert_eq!(task(&o, &id), again);
    // A watch with no connection listed was stopped by the owner (an Off that could not be saved leaves it "on" in the file):
    // a Check that logs in does not start it behind his back.
    o.watches.running.lock().unwrap().remove(&id).unwrap().abort();
    deliver(&o.rig, friend);
    assert!(o.watches.check(&id).await.unwrap().connected);
    assert!(!o.watches.running.lock().unwrap().contains_key(&id), "it stays stopped");
}
