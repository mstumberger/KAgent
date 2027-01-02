//! Changes of one watch at the same moment (mail-watch.md section 2 rule 11): a form that was saved meanwhile wins over the switch, and what
//! runs is always what is stored.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::json;
use tokio::sync::{mpsc, Semaphore};

use super::service::{form, office, office_of, Office};
use super::switch::{ready, seen};
use super::HOST;
use crate::mailwatch::run::{KeptPasswords, Passwords};
use crate::mailwatch::store::Refusal;
use crate::mailwatch::switch::{Switch, STALE};
use crate::mailwatch::Watch;

/// Passwords that wait for the test once, when they are asked for the watch with these words (`what`), as a keyring that is locked does. The
/// connection that runs asks too, for the watch it began with.
struct Slow {
    kept: KeptPasswords,
    holds: Arc<Mutex<Option<&'static str>>>,
    asked: mpsc::UnboundedSender<()>,
    go: Arc<Semaphore>,
}

#[async_trait]
impl Passwords for Slow {
    async fn get(&self, watch: &Watch) -> Option<String> {
        let held = self.holds.lock().unwrap().take_if(|what| *what == watch.what).is_some();
        if held {
            let _ = self.asked.send(());
            self.go.acquire().await.unwrap().forget();
        }
        self.kept.get(watch).await
    }
    async fn set(&self, watch: &Watch, password: &str) -> anyhow::Result<()> {
        self.kept.set(watch, password).await
    }
    async fn clear(&self, watch: &str) -> anyhow::Result<()> {
        self.kept.clear(watch).await
    }
}

struct Keyring {
    holds: Arc<Mutex<Option<&'static str>>>,
    asked: mpsc::UnboundedReceiver<()>,
    go: Arc<Semaphore>,
}

async fn slow_office() -> (Office, Keyring) {
    let (asked, asked_rx) = mpsc::unbounded_channel();
    let (holds, go) = (Arc::new(Mutex::new(None)), Arc::new(Semaphore::new(0)));
    let o = office_of(HOST, |kept| Arc::new(Slow { kept, holds: holds.clone(), asked, go: go.clone() })).await;
    (o, Keyring { holds, asked: asked_rx, go })
}

/// A connection runs exactly when the stored watch is on.
fn fits(o: &Office, id: &str) -> bool {
    o.watches.running.lock().unwrap().contains_key(id) == o.watches.store.get(id).unwrap().enabled
}

#[tokio::test]
async fn a_form_saved_between_the_look_and_the_switch_wins() {
    let (o, mut keyring) = slow_office().await;
    let id = ready(&o).await;
    let revision = seen(&o, &id).await;
    *keyring.holds.lock().unwrap() = Some("Say who wants what.");
    let on = tokio::spawn({
        let (watches, id) = (o.watches.clone(), id.clone());
        async move { watches.switch(&id, Switch::On(revision)).await }
    });
    // The revision was right, and now the keyring is asked.
    keyring.asked.recv().await.unwrap();
    let saved = o.watches.update(&id, form(json!({"what": "Say it short."}))).await.unwrap();
    keyring.go.add_permits(1);
    assert_eq!(on.await.unwrap(), Err(Refusal::Stale(STALE.into())));
    assert_eq!(o.watches.store.get(&id).unwrap(), saved);
    assert!(!saved.enabled && fits(&o, &id));
}

#[tokio::test]
async fn off_during_a_save_of_the_form_leaves_what_runs_and_what_is_stored_the_same() {
    let (o, mut keyring) = slow_office().await;
    let id = ready(&o).await;
    o.watches.update(&id, form(json!({"enabled": true}))).await.unwrap();
    *keyring.holds.lock().unwrap() = Some("Say it short.");
    let save = tokio::spawn({
        let (watches, id) = (o.watches.clone(), id.clone());
        async move { watches.update(&id, form(json!({"enabled": true, "what": "Say it short."}))).await }
    });
    keyring.asked.recv().await.unwrap();
    assert!(!o.watches.switch(&id, Switch::Off).await.unwrap().enabled && fits(&o, &id));
    keyring.go.add_permits(1);
    // The save came last, so the watch is on, and it runs.
    assert!(save.await.unwrap().unwrap().enabled && o.watches.store.get(&id).unwrap().enabled && fits(&o, &id));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn many_changes_at_once_end_with_what_is_stored() {
    let o = office().await;
    let id = ready(&o).await;
    for _ in 0..25 {
        let change = |on: Option<bool>| {
            let (watches, id) = (o.watches.clone(), id.clone());
            tokio::spawn(async move {
                match on {
                    Some(on) => watches.update(&id, form(json!({"enabled": on}))).await,
                    None => watches.switch(&id, Switch::Off).await,
                }
            })
        };
        for done in [change(Some(true)), change(None), change(Some(false)), change(Some(true)), change(None)] {
            done.await.unwrap().unwrap();
        }
        assert!(fits(&o, &id));
    }
    o.watches.switch(&id, Switch::Off).await.unwrap();
}
