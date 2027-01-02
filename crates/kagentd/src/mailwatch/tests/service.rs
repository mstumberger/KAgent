//! The owner's side (mail-watch.md sections 2, 6 and 10): saving, the password, Check, switching on, Read now. The mail server is the
//! tests' own, over TLS on this machine.

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use kagent_core::workflow::event::sha256_hex;
use serde_json::json;

use super::open::server;
use super::rig::{deliver, friend, mail, proven, rig, Shared};
use super::{all_text, bench, seal, FakeReader, FRIEND, HOST, PASSWORD, SERVER};
use crate::mailwatch::again::{CHANGED, NO_RECEIPT, RESET, WAS_READ};
use crate::mailwatch::check::{EMPTY, NO_HEADER, REFUSED};
use crate::mailwatch::claim::ReceiptState;
use crate::mailwatch::run::{KeptPasswords, Passwords};
use crate::mailwatch::service::{Form, MailWatches, NEEDS};
use crate::mailwatch::store::{Refusal, WatchStore};
use crate::mailwatch::wire::Dial;

pub struct Office {
    pub dir: tempfile::TempDir,
    pub watches: Arc<MailWatches>,
    pub reader: Arc<FakeReader>,
    pub rig: Shared,
}

pub async fn office() -> Office {
    office_of(HOST, |kept| Arc::new(kept)).await
}

/// An office whose mail server has a valid certificate for `name`, with the passwords as `keep` gives them.
pub async fn office_of(name: &str, keep: impl FnOnce(KeptPasswords) -> Arc<dyn Passwords>) -> Office {
    let rig = rig();
    let (root, at) = server(name, &rig).await;
    let b = bench();
    let (config, data) = (b.dir.path().join("config"), b.dir.path().join("mail-watch"));
    let watches = MailWatches {
        store: WatchStore::load(config.join("mail-watch.json"), seal()),
        shelf: Arc::new(b.shelf),
        passwords: keep(KeptPasswords { config, files_only: true }),
        dial: Dial::test(root, at),
        dir: data,
        events: tokio::sync::broadcast::channel(16).0,
        audit: None,
        running: Default::default(),
    };
    Office { dir: b.dir, watches: Arc::new(watches), reader: b.reader, rig }
}

pub fn form(change: serde_json::Value) -> Form {
    let mut v = json!({"name": "invoices", "account": {"host": HOST, "user": "me@example.com"}, "senders": [{"address": "Billing@Example.org"}],
        "auth": {"server": "MX.example.com"}, "what": "Say who wants what.", "model": "local::small"});
    for (key, value) in change.as_object().unwrap() {
        v[key] = value.clone();
    }
    serde_json::from_value(v).unwrap()
}

fn on() -> Form {
    form(json!({"enabled": true}))
}

#[tokio::test]
async fn a_new_watch_is_off_and_signed_whatever_the_request_says() {
    let o = office().await;
    let made = o.watches.create(on()).unwrap();
    assert!(!made.enabled && made.id.starts_with("mw_") && !made.mac.is_empty());
    assert_eq!((made.senders[0].address.as_str(), made.auth.server.as_str(), made.deliver.len()), (FRIEND, SERVER, 1));
    // What is on the disk is read again as signed, and nothing runs.
    let again = WatchStore::load(o.dir.path().join("config/mail-watch.json"), seal());
    assert_eq!((again.list().len(), again.list()[0].problem.clone(), again.on().len()), (1, None, 0));
    assert!(o.watches.running.lock().unwrap().is_empty());
    // A second one of the same name is refused; so is a form with a field nobody knows.
    assert!(matches!(o.watches.create(on()), Err(Refusal::Conflict(_))));
    assert!(serde_json::from_value::<Form>(json!({"name": "x", "shell": "true"})).is_err());
    assert!(matches!(o.watches.create(form(json!({"name": "other", "account": {"host": "10.0.0.1", "user": "me"}}))), Err(Refusal::Invalid(_))));
}

#[tokio::test]
async fn it_is_switched_on_only_with_a_password_a_model_and_a_check_of_this_account() {
    let o = office().await;
    deliver(&o.rig, friend);
    let id = o.watches.create(on()).unwrap().id;
    let needs = Err(Refusal::Conflict(NEEDS.into()));
    assert_eq!(o.watches.update(&id, on()).await.map(|w| w.enabled), needs);
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    assert_eq!(o.watches.update(&id, on()).await.map(|w| w.enabled), needs);
    assert!(o.watches.check(&id).await.unwrap().passed);
    assert_eq!(o.watches.update(&id, form(json!({"enabled": true, "model": null}))).await.map(|w| w.enabled), needs);
    // The check was of this server name: another name needs its own.
    assert_eq!(o.watches.update(&id, form(json!({"enabled": true, "auth": {"server": "mx.other.example"}}))).await.map(|w| w.enabled), needs);
    assert_eq!(o.watches.update(&id, on()).await.map(|w| w.enabled), Ok(true));
    assert_eq!(o.watches.running.lock().unwrap().len(), 1);
    // Switched off, its connection ends.
    assert_eq!(o.watches.update(&id, form(json!({}))).await.map(|w| w.enabled), Ok(false));
    assert!(o.watches.running.lock().unwrap().is_empty());
}

#[tokio::test]
async fn check_says_what_the_newest_message_carries_and_shows_nothing_of_it() {
    let o = office().await;
    let id = o.watches.create(on()).unwrap().id;
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    let empty = o.watches.check(&id).await.unwrap();
    assert_eq!((empty.passed, empty.connected, empty.reason.as_deref()), (false, true, Some(EMPTY)));
    deliver(&o.rig, |uid| mail(uid, b"From: someone@example.net\r\nSubject: hello\r\n\r\n".to_vec()));
    let bare = o.watches.check(&id).await.unwrap();
    assert_eq!((bare.passed, bare.reason.as_deref(), bare.headers), (false, Some(NO_HEADER), 0));
    deliver(&o.rig, friend);
    let good = o.watches.check(&id).await.unwrap();
    assert_eq!((good.passed, good.connected, good.idle, good.headers, good.dmarc.as_deref()), (true, true, true, 1, Some("pass")));
    let said = serde_json::to_string(&good).unwrap();
    assert!(!said.contains("SECRET SUBJECT") && !said.contains(FRIEND) && !said.contains("example.org"));
    // Only headers were asked for, and of one message.
    let sent = o.rig.lock().unwrap().commands.join("\n");
    assert!(!sent.contains("BODY.PEEK[]") && !sent.contains(PASSWORD));
    o.watches.set_password(&id, "a wrong password 4471").await.unwrap();
    let refused = o.watches.check(&id).await.unwrap();
    assert_eq!((refused.passed, refused.connected, refused.reason.as_deref()), (false, false, Some(REFUSED)));
}

#[tokio::test]
async fn the_password_is_a_private_file_that_no_answer_holds_and_goes_with_the_watch() {
    let o = office().await;
    let id = o.watches.create(on()).unwrap().id;
    for bad in ["", "two\nlines"] {
        assert!(matches!(o.watches.set_password(&id, bad).await, Err(Refusal::Invalid(_))));
    }
    assert!(matches!(o.watches.set_password("mw_00000000", PASSWORD).await, Err(Refusal::NotFound(_))));
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    let file = o.dir.path().join(format!("config/mail-watch-{id}.secret"));
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let list = o.watches.list().await;
    assert_eq!((list["watches"][0]["hasPassword"].clone(), list["watches"][0]["checked"].clone(), list["watches"][0]["mac"].clone()), (json!(true), json!(false), json!(null)));
    assert!(!list.to_string().contains(PASSWORD));
    // The watch's own files do not hold it either.
    assert!(!all_text(&o.dir.path().join("mail-watch")).contains(PASSWORD) && !std::fs::read_to_string(o.dir.path().join("config/mail-watch.json")).unwrap().contains(PASSWORD));
    o.watches.delete(&id).await.unwrap();
    assert!(!file.exists() && o.watches.store.list().is_empty());
    assert!(matches!(o.watches.delete(&id).await, Err(Refusal::NotFound(_))));
}

/// A watch with a password and one message that was claimed and never read.
pub async fn claimed(o: &Office) -> (String, String, u32) {
    let id = o.watches.create(on()).unwrap().id;
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    let uid = deliver(&o.rig, friend);
    let now = (o.watches.shelf.now)();
    o.watches.shelf.receipts.claim(&id, 7, uid, &proven(FRIEND), now).unwrap();
    let hash = sha256_hex(format!("mail:{id}:7:{uid}").as_bytes());
    (id, hash, uid)
}

#[tokio::test]
async fn read_now_reads_a_claimed_message_once() {
    let o = office().await;
    let (id, hash, uid) = claimed(&o).await;
    assert_eq!(o.watches.list().await["watches"][0]["receipts"][0]["state"], json!("claimed"));
    let read = o.watches.read_now(&id, &hash).await.unwrap();
    assert_eq!((read.state, read.session.as_deref(), read.uid), (ReceiptState::Read, Some("sess_1"), uid));
    assert_eq!(o.reader.asked.lock().unwrap().clone(), vec![(FRIEND.to_string(), format!("mail:{id}:7:{uid}"))]);
    assert!(String::from_utf8_lossy(&o.reader.given.lock().unwrap()[0]).contains("Please pay invoice 12"));
    assert_eq!(o.watches.read_now(&id, &hash).await, Err(Refusal::Conflict(WAS_READ.into())));
    assert_eq!(o.watches.read_now(&id, &"0".repeat(64)).await, Err(Refusal::NotFound(NO_RECEIPT.into())));
    assert_eq!(o.reader.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn read_now_refuses_a_message_that_is_not_the_one_that_was_claimed() {
    let o = office().await;
    let (id, hash, uid) = claimed(&o).await;
    // The same number now has other headers.
    o.rig.lock().unwrap().mails.iter_mut().find(|m| m.uid == uid).unwrap().headers = proven("other@example.org");
    assert_eq!(o.watches.read_now(&id, &hash).await, Err(Refusal::Conflict(CHANGED.into())));
    // The server numbered the mailbox anew.
    o.rig.lock().unwrap().uidvalidity = 8;
    assert_eq!(o.watches.read_now(&id, &hash).await, Err(Refusal::Conflict(RESET.into())));
    assert!(o.reader.asked.lock().unwrap().is_empty());
    assert_eq!(o.watches.shelf.receipts.list(&id)[0].state, ReceiptState::Claimed);
}
