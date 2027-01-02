//! The password belongs to one login (mail-watch.md section 2 rule 10): it never goes to another server and never with another user name.
//! The other server of these tests has a valid certificate for its name, so only the rule stands between it and the password.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::redact::Masker;
use serde_json::{json, Value};

use super::rig::{deliver, friend};
use super::service::{claimed, form, office, office_of, Office};
use super::{seal, signed, watch, HOST, PASSWORD};
use crate::mailwatch::run::{follow, open, KeptPasswords, Passwords, NO_PASSWORD};
use crate::mailwatch::service::NEEDS;
use crate::mailwatch::store::{Refusal, WatchStore};
use crate::mailwatch::Watch;

const OTHER: &str = "imap.attacker.example";

/// The account of `form` with some fields changed.
fn account(change: Value) -> Value {
    let mut a = json!({"host": HOST, "user": "me@example.com"});
    for (key, value) in change.as_object().unwrap() {
        a[key] = value.clone();
    }
    json!({"account": a})
}

/// A watch of the first login with its password.
async fn with_password(o: &Office) -> String {
    let id = o.watches.create(form(json!({}))).unwrap().id;
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    assert!(has(o, &id).await);
    id
}

async fn has(o: &Office, id: &str) -> bool {
    o.watches.view(&o.watches.store.get(id).unwrap()).await["hasPassword"] == json!(true)
}

fn secret(o: &Office, id: &str) -> std::path::PathBuf {
    o.dir.path().join(format!("config/mail-watch-{id}.secret"))
}

/// The server was not spoken to at all.
fn untouched(o: &Office) -> bool {
    let rig = o.rig.lock().unwrap();
    rig.commands.is_empty() && rig.logins == 0
}

#[tokio::test]
async fn another_host_clears_the_password_and_check_makes_no_login_there() {
    let o = office_of(OTHER, |kept| Arc::new(kept)).await;
    deliver(&o.rig, friend);
    let id = with_password(&o).await;
    o.watches.update(&id, form(account(json!({"host": OTHER})))).await.unwrap();
    let checked = o.watches.check(&id).await.unwrap();
    assert_eq!((checked.connected, checked.reason.as_deref()), (false, Some(NO_PASSWORD)));
    assert!(untouched(&o) && !has(&o, &id).await && !secret(&o, &id).exists());
    // Saved again by the owner it is used there, and going back to the first server does not take it along.
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    assert!(o.watches.check(&id).await.unwrap().passed);
    o.watches.update(&id, form(json!({}))).await.unwrap();
    assert!(!has(&o, &id).await && !secret(&o, &id).exists());
}

#[tokio::test]
async fn another_user_clears_the_password_and_check_makes_no_login() {
    let o = office().await;
    let id = with_password(&o).await;
    o.watches.update(&id, form(account(json!({"user": "other@example.com"})))).await.unwrap();
    assert_eq!(o.watches.check(&id).await.unwrap().reason.as_deref(), Some(NO_PASSWORD));
    assert!(untouched(&o) && !has(&o, &id).await && !secret(&o, &id).exists());
}

/// The rules refuse any port but 993, so no form gets that far; the password is still not given for another one.
#[tokio::test]
async fn another_port_is_another_login() {
    let o = office().await;
    let id = with_password(&o).await;
    assert!(matches!(o.watches.update(&id, form(account(json!({"port": 994})))).await, Err(Refusal::Invalid(_))));
    assert!(has(&o, &id).await);
    let mut other = o.watches.store.get(&id).unwrap();
    other.account.port = 994;
    assert_eq!(o.watches.passwords.get(&other).await, None);
}

#[tokio::test]
async fn a_change_of_anything_else_keeps_the_password() {
    let o = office().await;
    let id = with_password(&o).await;
    for change in [
        json!({}),
        account(json!({"pollSeconds": 600, "mailbox": "INBOX"})),
        account(json!({"mailbox": "Invoices"})),
        account(json!({"host": HOST.to_uppercase()})),
        json!({"name": "bills", "what": "Say it short.", "auth": {"server": "mx.other.example"}, "model": null}),
    ] {
        o.watches.update(&id, form(change.clone())).await.unwrap();
        assert!(has(&o, &id).await, "{change}");
    }
    assert!(o.watches.check(&id).await.unwrap().connected);
}

/// Passwords that cannot be cleared while `stuck`.
struct Stuck {
    kept: KeptPasswords,
    stuck: Arc<AtomicBool>,
}

#[async_trait]
impl Passwords for Stuck {
    async fn get(&self, watch: &Watch) -> Option<String> {
        self.kept.get(watch).await
    }
    async fn set(&self, watch: &Watch, password: &str) -> anyhow::Result<()> {
        self.kept.set(watch, password).await
    }
    async fn clear(&self, watch: &str) -> anyhow::Result<()> {
        anyhow::ensure!(!self.stuck.load(Ordering::SeqCst), "the keyring is locked");
        self.kept.clear(watch).await
    }
    fn begin(&self, watch: &str) -> std::io::Result<()> {
        self.kept.begin(watch)
    }
    fn forget(&self, watch: &str) {
        self.kept.forget(watch)
    }
}

#[tokio::test]
async fn a_password_that_cannot_be_cleared_saves_nothing() {
    let stuck = Arc::new(AtomicBool::new(true));
    let o = office_of(HOST, |kept| Arc::new(Stuck { kept, stuck: stuck.clone() })).await;
    let id = with_password(&o).await;
    let (before, file) = (o.watches.store.get(&id).unwrap(), o.dir.path().join("config/mail-watch.json"));
    let written = std::fs::read(&file).unwrap();
    let change = || form(json!({"name": "bills", "account": {"host": OTHER, "user": "me@example.com"}}));
    assert!(matches!(o.watches.update(&id, change()).await, Err(Refusal::Failed(why)) if why.contains("nothing was saved") && !why.contains(PASSWORD)));
    assert_eq!((o.watches.store.get(&id).unwrap(), std::fs::read(&file).unwrap()), (before, written));
    assert!(has(&o, &id).await);
    // A change that keeps the login needs no clearing, and when it works again the change is saved.
    o.watches.update(&id, form(json!({"name": "bills"}))).await.unwrap();
    stuck.store(false, Ordering::SeqCst);
    assert_eq!(o.watches.update(&id, change()).await.unwrap().account.host, OTHER);
}

#[tokio::test]
async fn a_form_that_is_refused_clears_nothing() {
    let o = office().await;
    let id = with_password(&o).await;
    o.watches.create(form(json!({"name": "other"}))).unwrap();
    let to_other = |more: Value| {
        let mut change = account(json!({"host": OTHER}));
        change.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        form(change)
    };
    assert!(matches!(o.watches.update(&id, to_other(json!({"name": "other"}))).await, Err(Refusal::Conflict(why)) if why != NEEDS));
    assert!(matches!(o.watches.update(&id, to_other(json!({"what": ""}))).await, Err(Refusal::Invalid(_))));
    assert_eq!(o.watches.update(&id, to_other(json!({"enabled": true}))).await, Err(Refusal::Conflict(NEEDS.into())));
    assert!(has(&o, &id).await && o.watches.store.get(&id).unwrap().account.host == HOST);
}

/// A Check of the new server that passed once does not let the password of the old one switch the watch on there.
#[tokio::test]
async fn a_passed_check_of_the_other_login_does_not_switch_the_watch_on_with_this_password() {
    let o = office_of(OTHER, |kept| Arc::new(kept)).await;
    deliver(&o.rig, friend);
    let id = with_password(&o).await;
    let there = |on: bool| {
        let mut change = account(json!({"host": OTHER}));
        change["enabled"] = json!(on);
        form(change)
    };
    o.watches.update(&id, there(false)).await.unwrap();
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    assert!(o.watches.check(&id).await.unwrap().passed);
    o.watches.update(&id, form(json!({}))).await.unwrap();
    o.watches.set_password(&id, "the password of the first server").await.unwrap();
    let logins = o.rig.lock().unwrap().logins;
    assert_eq!(o.watches.update(&id, there(true)).await, Err(Refusal::Conflict(NEEDS.into())));
    assert!(has(&o, &id).await && o.watches.running.lock().unwrap().is_empty());
    assert_eq!(o.rig.lock().unwrap().logins, logins);
}

/// What a Check, Read now or a running watch does when it has one account in hand and the store has the password of another: both ways round.
#[tokio::test]
async fn one_accounts_password_is_never_used_with_the_other_account_at_the_same_moment() {
    let o = office_of(OTHER, |kept| Arc::new(kept)).await;
    let (id, hash, _) = claimed(&o).await;
    let old = o.watches.store.get(&id).unwrap();
    let new = Watch { account: crate::mailwatch::Account { host: OTHER.into(), ..old.account.clone() }, ..old.clone() };
    // The new account is in hand, the old password still there: as after a stop between the two steps, or a clear that did not reach the keyring.
    let (dial, kept, shelf) = (&o.watches.dial, &o.watches.passwords, &o.watches.shelf);
    assert!(open(&new, dial, kept.as_ref(), &shelf.states).await.is_err());
    o.watches.store.put(new.clone()).unwrap();
    assert!(o.watches.read_now(&id, &hash).await.is_err());
    assert!(!o.watches.check(&id).await.unwrap().connected);
    let running = tokio::spawn(follow(Watch { enabled: true, ..new.clone() }, dial.clone(), kept.clone(), shelf.clone()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    running.abort();
    assert!(untouched(&o));
    // The new password is there, the old account still in hand.
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    assert_eq!((kept.get(&old).await, kept.get(&new).await.as_deref()), (None, Some(PASSWORD)));
}

#[tokio::test]
async fn a_watch_file_written_by_another_program_gets_no_password() {
    let mut o = office_of(OTHER, |kept| Arc::new(kept)).await;
    let id = with_password(&o).await;
    let file = o.dir.path().join("config/mail-watch.json");
    std::fs::write(&file, std::fs::read_to_string(&file).unwrap().replace(HOST, OTHER)).unwrap();
    Arc::get_mut(&mut o.watches).unwrap().store = WatchStore::load(file, seal());
    assert!(o.watches.store.get(&id).unwrap().problem.is_some());
    assert_eq!(o.watches.check(&id).await.unwrap().reason.as_deref(), Some(NO_PASSWORD));
    // The owner saves the whole form as it stands there: signed, and still without the password.
    o.watches.update(&id, form(account(json!({"host": OTHER})))).await.unwrap();
    assert_eq!(o.watches.check(&id).await.unwrap().reason.as_deref(), Some(NO_PASSWORD));
    assert!(untouched(&o));
}

#[tokio::test]
async fn a_secret_without_its_login_is_none_and_the_redactor_knows_the_password_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (kept, w) = (KeptPasswords { config: dir.path().into(), files_only: true }, signed(watch()));
    let file = dir.path().join(format!("mail-watch-{}.secret", w.id));
    std::fs::write(&file, PASSWORD).unwrap();
    assert_eq!(kept.get(&w).await, None);
    // Characters that mean something in an address or a record are the password's own.
    for password in ["made-up://pass word 5520", "a@b.example:made-up-5521", "{\"made\": \"up-5522\"}", " starts-with-a-space-5523"] {
        kept.set(&w, password).await.unwrap();
        assert_eq!(kept.get(&w).await.as_deref(), Some(password));
        let said = Masker::new(Vec::new).mask(&format!("x {password} y"));
        assert!(!said.contains(password.trim()) && said.contains("<redacted: "), "{said}");
    }
    // The user name is no secret: the page shows it.
    assert_eq!(Masker::new(Vec::new).mask(&w.account.user), w.account.user);
}

/// What a clear forgives: only a keyring that does not answer, and only when the mark reads exactly `none` or `file`.
#[tokio::test]
async fn a_clear_forgives_only_a_silent_keyring_and_only_by_a_mark_that_says_so() {
    use crate::secrets::KeyringSilent;
    let dir = tempfile::tempdir().unwrap();
    let (kept, w) = (KeptPasswords { config: dir.path().into(), files_only: true }, signed(watch()));
    let silent = || Err(anyhow::Error::from(KeyringSilent { kind: "mail-watch".into(), had_file: false }));
    let mark = dir.path().join(format!("mail-watch-{}-kept.secret", w.id));
    let read = || std::fs::read_to_string(&mark).unwrap();
    // A watch from before the mark, or after a restore without keys: no mark, so not forgiven.
    assert!(kept.cleared(&w.id, silent()).is_err() && !mark.exists());
    // Made now: `none`. A watch with a wrong host and no password is corrected and deleted on a machine without a keyring.
    kept.begin(&w.id).unwrap();
    assert_eq!(read(), "none");
    kept.cleared(&w.id, silent()).unwrap();
    // A delete the keyring refused, or a file that could not be removed, is never forgiven.
    assert!(kept.cleared(&w.id, Err(anyhow::anyhow!("the keyring refused the delete"))).is_err());
    // Kept by a store that cannot reach the keyring: `file`, forgiven, and a clear sets it back.
    kept.set(&w, PASSWORD).await.unwrap();
    assert_eq!(read(), "file");
    kept.cleared(&w.id, silent()).unwrap();
    assert_eq!(read(), "none");
    // A mark that cannot be read as text, is empty, or says anything else is not forgiven.
    for odd in [&b"\xff\xfe"[..], b"", b"keyring", b"both", b"file\n", b"x"] {
        std::fs::write(&mark, odd).unwrap();
        assert!(kept.cleared(&w.id, silent()).is_err(), "{odd:?}");
        assert_eq!(std::fs::read(&mark).unwrap(), odd, "a refused clear leaves the mark");
    }
    // A save never lowers it: a password kept in the file while the mark says the keyring may hold one stays `both`.
    for odd in ["both", "keyring", ""] {
        std::fs::write(&mark, odd).unwrap();
        kept.set(&w, PASSWORD).await.unwrap();
        assert_eq!(read(), "both", "{odd:?}");
        assert!(kept.cleared(&w.id, silent()).is_err());
    }
    // A read writes no mark: what was found in the file says nothing of the keyring.
    std::fs::remove_file(&mark).unwrap();
    assert_eq!(kept.get(&w).await.as_deref(), Some(PASSWORD));
    assert!(!mark.exists());
    // A sure clear takes the file and sets the mark back; the watch's end takes the mark.
    kept.clear(&w.id).await.unwrap();
    assert!(kept.get(&w).await.is_none() && read() == "none");
    kept.forget(&w.id);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "no file is left");
}

/// The mark is raised before the store is asked, by whether the store may reach the keyring.
#[test]
fn the_mark_only_goes_up() {
    use crate::mailwatch::run::raised;
    for now in [None, Some("none"), Some("file"), Some("both"), Some("keyring"), Some("")] {
        assert_eq!(raised(now, true), "both", "{now:?}");
    }
    assert_eq!((raised(Some("none"), false), raised(Some("file"), false)), ("file", "file"));
    for now in [None, Some("both"), Some("keyring"), Some(""), Some("file\n")] {
        assert_eq!(raised(now, false), "both", "{now:?}");
    }
}

/// The store itself, on a machine where no keyring answers: the file goes, and the answer says that the keyring may hold it,
/// with or without a file. The watch forgives it only by its mark.
#[tokio::test]
async fn a_clear_against_a_keyring_that_does_not_answer() {
    use crate::secrets::{KeyringSilent, TokenStore};
    let dir = tempfile::tempdir().unwrap();
    let files = KeptPasswords { config: dir.path().into(), files_only: true };
    let kept = KeptPasswords { config: dir.path().into(), files_only: false };
    let mut w = signed(watch());
    w.id = "w1".into();
    let file = dir.path().join("mail-watch-w1.secret");
    let store = || TokenStore::KeyringOf { kind: "mail-watch", label: "KAgent mailbox watch", id: "w1".into(), file: file.clone() };
    for had_file in [true, false] {
        if had_file {
            std::fs::write(&file, "x").unwrap();
        }
        let why = store().clear_surely_without_keyring().await.unwrap_err();
        assert_eq!(why.downcast_ref::<KeyringSilent>().map(|k| k.had_file), Some(had_file));
        assert!(!file.exists(), "the plain copy is removed whatever the keyring says");
    }
    // Kept in the file only, since the watch was made: forgiven.
    files.begin("w1").unwrap();
    files.set(&w, PASSWORD).await.unwrap();
    kept.cleared("w1", store().clear_surely_without_keyring().await).unwrap();
    assert!(!file.exists());
    // No mark (a watch from before it): the same save leaves `both`, and the silent keyring is not forgiven.
    files.forget("w1");
    files.set(&w, PASSWORD).await.unwrap();
    let why = kept.cleared("w1", store().clear_surely_without_keyring().await).unwrap_err().to_string();
    assert!(why.contains("may still be in it"), "{why}");
}

#[tokio::test]
async fn a_watch_whose_password_cannot_be_cleared_is_not_deleted() {
    let stuck = Arc::new(AtomicBool::new(true));
    let o = office_of(HOST, |kept| Arc::new(Stuck { kept, stuck: stuck.clone() })).await;
    let id = with_password(&o).await;
    let written = std::fs::read(o.dir.path().join("config/mail-watch.json")).unwrap();
    assert!(matches!(o.watches.delete(&id, false).await, Err(Refusal::Failed(why)) if why.contains("was not deleted") && !why.contains(PASSWORD)));
    // The watch and its password are both still there: no password is left without its watch.
    assert!(o.watches.store.get(&id).is_some() && has(&o, &id).await);
    assert_eq!(std::fs::read(o.dir.path().join("config/mail-watch.json")).unwrap(), written);
    // The owner's way out when the keyring is gone for good: that watch goes, though its password could not be cleared.
    let other = o.watches.create(form(json!({"name": "second"}))).unwrap().id;
    o.watches.set_password(&other, PASSWORD).await.unwrap();
    o.watches.delete(&other, true).await.unwrap();
    assert!(o.watches.store.get(&other).is_none() && o.watches.store.get(&id).is_some());
    stuck.store(false, Ordering::SeqCst);
    o.watches.delete(&id, false).await.unwrap();
    assert!(o.watches.store.get(&id).is_none() && !o.dir.path().join(format!("config/mail-watch-{id}.secret")).exists());
    // No mark of where a password may be is left of either watch.
    let left: Vec<String> = std::fs::read_dir(o.dir.path().join("config")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).filter(|n| n.ends_with("-kept.secret")).collect();
    assert!(left.is_empty(), "{left:?}");
    assert!(matches!(o.watches.delete(&id, false).await, Err(Refusal::NotFound(_))));
}
