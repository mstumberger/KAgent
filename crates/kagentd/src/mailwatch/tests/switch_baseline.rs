//! Where a watch starts when it is switched on (mail-watch.md section 4 rule 1): at the mail that comes from then on, by either route. What
//! is no switching on goes on where it was.

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use serde_json::json;

use super::reading::{gated, running, soon, How};
use super::rig::{deliver, friend};
use super::service::{form, office, Office};
use super::switch::{ready, seen};
use crate::mailwatch::store::Refusal;
use crate::mailwatch::switch::{Switch, STOPPED};

/// Wait until the watch has looked at all that is in the mailbox, whether it read it or passed over it.
async fn looked(o: &Office, id: &str) {
    let next = o.rig.lock().unwrap().uidnext;
    soon(async {
        while !o.watches.shelf.states.get(id).is_some_and(|s| !s.account.is_empty() && s.next == next) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}

/// The numbers of the messages that were read, oldest first.
fn read(o: &Office) -> Vec<u32> {
    o.reader.asked.lock().unwrap().iter().map(|(_, key)| key.rsplit(':').next().unwrap().parse().unwrap()).collect()
}

async fn on(o: &Office, id: &str, by_form: bool) -> Result<(), Refusal> {
    match by_form {
        true => o.watches.update(id, form(json!({"enabled": true}))).await.map(|_| ()),
        false => o.watches.switch(id, Switch::On(seen(o, id).await)).await.map(|_| ()),
    }
}

#[tokio::test]
async fn mail_that_came_while_the_watch_was_off_is_not_read() {
    for by_form in [true, false] {
        let o = office().await;
        let id = ready(&o).await;
        on(&o, &id, by_form).await.unwrap();
        looked(&o, &id).await;
        o.watches.switch(&id, Switch::Off).await.unwrap();
        deliver(&o.rig, friend);
        on(&o, &id, by_form).await.unwrap();
        looked(&o, &id).await;
        assert_eq!((read(&o), o.watches.shelf.receipts.list(&id).len()), (vec![], 0), "by the form: {by_form}");
        // What comes from now on is read: here a new connection finds it, as after a start of KAgent.
        let after = deliver(&o.rig, friend);
        o.watches.restart(&id);
        looked(&o, &id).await;
        assert_eq!(read(&o), vec![after], "by the form: {by_form}");
        // It would go on in the second round, and make its folder again after that is removed.
        o.watches.switch(&id, Switch::Off).await.unwrap();
    }
}

/// A connection that is stopped can be in the middle of storing its place. Off waits for its end, so it never writes over the new start.
#[tokio::test]
async fn off_answers_when_the_connection_has_ended() {
    for by_form in [true, false] {
        let o = office().await;
        let id = ready(&o).await;
        on(&o, &id, by_form).await.unwrap();
        let task = o.watches.running.lock().unwrap().get(&id).unwrap().abort_handle();
        match by_form {
            true => drop(o.watches.update(&id, form(json!({}))).await.unwrap()),
            false => drop(o.watches.switch(&id, Switch::Off).await.unwrap()),
        }
        assert!(task.is_finished(), "by the form: {by_form}");
    }
}

#[tokio::test]
async fn a_watch_that_stays_on_reads_what_came_while_nothing_was_connected() {
    let o = office().await;
    let id = ready(&o).await;
    on(&o, &id, true).await.unwrap();
    looked(&o, &id).await;
    // Not connected, but not switched off: KAgent was not running, or the owner saves other words.
    let mut came = Vec::new();
    for what in ["Say who wants what.", "Say it short."] {
        let old = o.watches.running.lock().unwrap().get(&id).map(|t| t.abort_handle()).unwrap();
        old.abort();
        came.push(deliver(&o.rig, friend));
        o.watches.update(&id, form(json!({"enabled": true, "what": what}))).await.unwrap();
        looked(&o, &id).await;
        assert_eq!(read(&o), came);
    }
    // On for one that is on already starts nothing anew either.
    let before = o.watches.shelf.states.get(&id).unwrap();
    on(&o, &id, false).await.unwrap();
    assert_eq!(o.watches.shelf.states.get(&id).unwrap(), before);
}

#[tokio::test]
async fn on_after_an_off_that_could_not_be_saved_starts_anew_too() {
    let mut o = office().await;
    let mut doors = gated(&mut o, How::Reads);
    let (id, _) = running(&o).await;
    doors.began.recv().await.unwrap();
    let (config, aside) = (o.dir.path().join("config"), o.dir.path().join("aside"));
    std::fs::rename(&config, &aside).unwrap();
    std::fs::write(&config, "").unwrap();
    assert_eq!(o.watches.switch(&id, Switch::Off).await, Err(Refusal::Failed(STOPPED.into())));
    std::fs::remove_file(&config).unwrap();
    std::fs::rename(&aside, &config).unwrap();
    deliver(&o.rig, friend);
    doors.go.add_permits(9);
    on(&o, &id, false).await.unwrap();
    looked(&o, &id).await;
    assert!(doors.began.try_recv().is_err(), "nothing that came while it was stopped is read");
}

#[tokio::test]
async fn a_start_that_cannot_be_stored_switches_nothing_on() {
    let o = office().await;
    let id = ready(&o).await;
    on(&o, &id, true).await.unwrap();
    looked(&o, &id).await;
    o.watches.switch(&id, Switch::Off).await.unwrap();
    let folder = o.dir.path().join("mail-watch/state");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o500)).unwrap(); // not a program
    for by_form in [true, false] {
        assert!(matches!(on(&o, &id, by_form).await, Err(Refusal::Failed(_))), "by the form: {by_form}");
        assert!(!o.watches.store.get(&id).unwrap().enabled && o.watches.running.lock().unwrap().is_empty());
    }
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap(); // not a program
    on(&o, &id, false).await.unwrap();
}
