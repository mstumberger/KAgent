//! One reading of a message at a time, to its end (mail-watch.md section 6 rule 5). The reader of these tests stops in the middle until
//! the test lets it go on, so no test depends on how fast something is.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::audit::remote::{scope, RemoteOrigin, REVOKED};
use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc, Semaphore};

use super::rig::{connected, deliver, friend, proven};
use super::service::{claimed, form, office, Office};
use super::{FRIEND, PASSWORD};
use crate::mailwatch::again::{BROKE, BUSY, WAS_READ};
use crate::mailwatch::claim::{Receipt, ReceiptState};
use crate::mailwatch::look::{look, Incoming, Reader};
use crate::mailwatch::state::{mark, Seen};
use crate::mailwatch::store::Refusal;
use crate::mailwatch::switch::Switch;
use crate::mailwatch::Watch;
use crate::tasks::store::policy::Word;

#[derive(Clone, Copy, PartialEq)]
pub enum How {
    Reads,
    Fails,
    Panics,
}

/// A reader that says when it began, goes on when it may, and says when it is over, also when it was dropped.
struct Gate {
    began: mpsc::UnboundedSender<String>,
    over: mpsc::UnboundedSender<()>,
    go: Arc<Semaphore>,
    how: Arc<Mutex<How>>,
}

struct Over(mpsc::UnboundedSender<()>);

impl Drop for Over {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

#[async_trait]
impl Reader for Gate {
    async fn read(&self, _watch: &Watch, mail: &Incoming<'_>) -> Result<Option<String>, &'static str> {
        let _over = Over(self.over.clone());
        let _ = self.began.send(mail.key.to_string());
        self.go.acquire().await.unwrap().forget();
        let how = *self.how.lock().unwrap();
        match how {
            How::Reads => Ok(Some("sess_1".into())),
            How::Fails => Err("the model gave no answer"),
            How::Panics => panic!("the reader of the tests breaks"),
        }
    }
}

pub struct Doors {
    pub began: mpsc::UnboundedReceiver<String>,
    pub over: mpsc::UnboundedReceiver<()>,
    pub go: Arc<Semaphore>,
    how: Arc<Mutex<How>>,
}

/// An office whose reader waits for the test.
pub fn gated(o: &mut Office, how: How) -> Doors {
    let ((began, began_rx), (over, over_rx)) = (mpsc::unbounded_channel(), mpsc::unbounded_channel());
    let (go, how) = (Arc::new(Semaphore::new(0)), Arc::new(Mutex::new(how)));
    let watches = Arc::get_mut(&mut o.watches).unwrap();
    Arc::get_mut(&mut watches.shelf).unwrap().reader = Arc::new(Gate { began, over, go: go.clone(), how: how.clone() });
    Doors { began: began_rx, over: over_rx, go, how }
}

/// What has to come without another step of the test: a wait that does not end is a failure, not a test that hangs.
pub async fn soon<F: Future>(f: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(30), f).await.expect("it did not come")
}

/// A watch that is on and has a message that came while KAgent was not running, which its first look reads.
pub async fn running(o: &Office) -> (String, String) {
    let id = o.watches.create(form(json!({}))).unwrap().id;
    o.watches.set_password(&id, PASSWORD).await.unwrap();
    let uid = deliver(&o.rig, friend);
    assert!(o.watches.check(&id).await.unwrap().passed);
    o.watches.update(&id, form(json!({"enabled": true}))).await.unwrap();
    let first = o.watches.running.lock().unwrap().remove(&id).unwrap();
    first.abort();
    let _ = first.await;
    let account = mark(&o.watches.store.get(&id).unwrap().account);
    o.watches.shelf.states.save(&id, &Seen { account, uidvalidity: 7, next: uid, refused: 0 }).unwrap();
    o.watches.restart(&id);
    let hash = kagent_core::workflow::event::sha256_hex(format!("mail:{id}:7:{uid}").as_bytes());
    (id, hash)
}

/// The first receipt as the page gets it.
async fn shown(o: &Office) -> Value {
    o.watches.list().await["watches"][0]["receipts"][0].clone()
}

fn receipt(o: &Office, id: &str) -> Receipt {
    o.watches.shelf.receipts.list(id)[0].clone()
}

fn bodies(o: &Office) -> usize {
    o.rig.lock().unwrap().commands.iter().filter(|c| c.contains("BODY.PEEK[]")).count()
}

/// The event after which a page that loads the list sees no reading any more.
async fn told(events: &mut broadcast::Receiver<AgentEvent>, o: &Office) {
    while !matches!(soon(events.recv()).await.unwrap(), AgentEvent::MailWatchChanged) {}
    assert_eq!(shown(o).await["reading"], json!(false), "the event comes after the mark is gone");
}

#[tokio::test]
async fn two_read_now_at_once_are_one_reading_and_one_refusal() {
    let mut o = office().await;
    let mut doors = gated(&mut o, How::Reads);
    let (id, hash, _) = claimed(&o).await;
    assert_eq!(shown(&o).await["reading"], json!(false));
    let first = tokio::spawn({
        let (watches, id, hash) = (o.watches.clone(), id.clone(), hash.clone());
        async move { watches.read_now(&id, &hash).await }
    });
    doors.began.recv().await.unwrap();
    // Enough for both, if there were a second.
    doors.go.add_permits(2);
    assert_eq!(o.watches.read_now(&id, &hash).await, Err(Refusal::Conflict(BUSY.into())));
    assert_eq!((shown(&o).await["state"].clone(), shown(&o).await["reading"].clone()), (json!("claimed"), json!(true)));
    assert_eq!(first.await.unwrap().unwrap().state, ReceiptState::Read);
    assert!(doors.began.try_recv().is_err() && bodies(&o) == 1);
    assert_eq!((shown(&o).await["state"].clone(), shown(&o).await["reading"].clone()), (json!("read"), json!(false)));
    assert_eq!(o.watches.read_now(&id, &hash).await, Err(Refusal::Conflict(WAS_READ.into())));
}

#[tokio::test]
async fn read_now_during_the_watchs_own_first_reading_is_refused_and_the_list_says_it() {
    let mut o = office().await;
    let mut doors = gated(&mut o, How::Reads);
    let (id, hash) = running(&o).await;
    doors.began.recv().await.unwrap();
    doors.go.add_permits(2);
    assert_eq!(o.watches.read_now(&id, &hash).await, Err(Refusal::Conflict(BUSY.into())));
    let seen = shown(&o).await;
    assert_eq!((&seen["hash"], &seen["state"], &seen["reading"]), (&json!(hash), &json!("claimed"), &json!(true)));
    let mut events = o.watches.events.subscribe();
    doors.over.recv().await.unwrap();
    told(&mut events, &o).await;
    assert_eq!(receipt(&o, &id).state, ReceiptState::Read);
    assert!(doors.began.try_recv().is_err() && bodies(&o) == 1);
}

#[tokio::test]
async fn a_request_that_goes_away_does_not_end_the_reading() {
    let mut o = office().await;
    let mut doors = gated(&mut o, How::Reads);
    let (id, hash, _) = claimed(&o).await;
    {
        let watches = o.watches.clone();
        let request = watches.read_now(&id, &hash);
        tokio::select! {
            _ = request => panic!("the reader waits"),
            began = doors.began.recv() => assert!(began.is_some()),
        }
    }
    // The request is dropped here.
    assert!(doors.over.try_recv().is_err());
    assert_eq!(shown(&o).await["reading"], json!(true));
    let mut events = o.watches.events.subscribe();
    doors.go.add_permits(1);
    told(&mut events, &o).await;
    assert_eq!((receipt(&o, &id).state, receipt(&o, &id).session.as_deref()), (ReceiptState::Read, Some("sess_1")));
}

#[tokio::test]
async fn a_reading_that_was_aborted_failed_or_broke_leaves_no_mark() {
    let mut o = office().await;
    let mut doors = gated(&mut o, How::Panics);
    let (id, hash) = running(&o).await;
    doors.began.recv().await.unwrap();
    // Aborted: the watch is switched off in the middle of its reading.
    let mut events = o.watches.events.subscribe();
    o.watches.switch(&id, Switch::Off).await.unwrap();
    doors.over.recv().await.unwrap();
    while o.watches.shelf.reading.has(&receipt(&o, &id).key) {
        events.recv().await.unwrap();
    }
    assert_eq!((receipt(&o, &id).state, shown(&o).await["reading"].clone()), (ReceiptState::Claimed, json!(false)));
    // Broken: a fixed sentence, the receipt as it was.
    doors.go.add_permits(3);
    assert_eq!(o.watches.read_now(&id, &hash).await, Err(Refusal::Failed(BROKE.into())));
    assert_eq!((receipt(&o, &id).state, shown(&o).await["reading"].clone()), (ReceiptState::Claimed, json!(false)));
    *doors.how.lock().unwrap() = How::Fails;
    assert_eq!(o.watches.read_now(&id, &hash).await.unwrap().state, ReceiptState::Failed);
    assert_eq!(shown(&o).await["reading"], json!(false));
    *doors.how.lock().unwrap() = How::Reads;
    assert_eq!(o.watches.read_now(&id, &hash).await.unwrap().state, ReceiptState::Read);
}

/// remote.md section 10.1: nothing of a phone goes on behind its revoke, though the reading has a task of its own.
#[tokio::test]
async fn a_revoked_phone_ends_its_reading() {
    let mut o = office().await;
    let mut doors = gated(&mut o, How::Reads);
    let (id, hash, _) = claimed(&o).await;
    let phone = RemoteOrigin { device: "d_1a2b3c4d".into(), ..RemoteOrigin::default() };
    let stay = phone.stay.clone();
    let asked = tokio::spawn({
        let (watches, id, hash) = (o.watches.clone(), id.clone(), hash.clone());
        scope(Some(phone), async move { watches.read_now(&id, &hash).await })
    });
    doors.began.recv().await.unwrap();
    stay.end();
    assert_eq!(asked.await.unwrap(), Err(Refusal::Conflict(REVOKED.into())));
    assert_eq!((receipt(&o, &id).state, shown(&o).await["reading"].clone()), (ReceiptState::Claimed, json!(false)));
}

/// The watch's look comes to a message that Read now reads at this moment, as after a stop between the claim and what was seen.
#[tokio::test]
async fn a_look_passes_over_a_message_that_read_now_is_reading() {
    let mut o = office().await;
    let mut doors = gated(&mut o, How::Reads);
    let (id, hash, uid) = claimed(&o).await;
    let w = o.watches.store.get(&id).unwrap();
    let before = Seen { account: mark(&w.account), uidvalidity: 7, next: uid, refused: 0 };
    o.watches.shelf.states.save(&id, &before).unwrap();
    let asked = tokio::spawn({
        let watches = o.watches.clone();
        let id = id.clone();
        async move { watches.read_now(&id, &hash).await }
    });
    doors.began.recv().await.unwrap();
    let mut client = connected(&o.rig).await;
    let mailbox = client.examine("INBOX").await.unwrap();
    soon(look(&mut client, &w, mailbox, &o.watches.shelf)).await.unwrap();
    assert_eq!(o.watches.decisions(&id).unwrap().last().unwrap().decision, Word::Duplicate);
    doors.go.add_permits(1);
    assert_eq!(asked.await.unwrap().unwrap().state, ReceiptState::Read);
    assert!(doors.began.try_recv().is_err());
    // A mark without a receipt: nothing is claimed or passed over, and the message comes again.
    let next = deliver(&o.rig, |uid| super::rig::mail(uid, proven(FRIEND)));
    let held = o.watches.shelf.reading.enter(&format!("mail:{id}:7:{next}")).unwrap();
    assert!(look(&mut client, &w, mailbox, &o.watches.shelf).await.is_err());
    assert_eq!((o.watches.shelf.receipts.list(&id).len(), o.watches.shelf.states.get(&id).unwrap().next), (1, next));
    drop(held);
    doors.go.add_permits(1);
    look(&mut client, &w, mailbox, &o.watches.shelf).await.unwrap();
    assert_eq!(o.watches.shelf.receipts.list(&id).len(), 2);
}
