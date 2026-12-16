//! notices.md section 7: the buttons of a card's notice on a fake notification bus (never the session bus). Open opens and answers nothing;
//! Deny denies the card its notice was made for, once, through the card route; there is no Allow; a desktop without buttons gets the
//! plain notice.

use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::permission::{ApprovalDecision, ApprovalVia, PermissionBroker};
use tokio_util::sync::CancellationToken;

use super::buttons::{deny, Buttons, NoticeBus, Press, Shown, Signal, ACTIONS, DENIED, DENY, OPEN};
use super::*;

/// A notice the fake bus showed: its text and its buttons (key, label).
type ShownNotice = (String, Vec<(String, String)>);

#[derive(Default)]
struct FakeBus {
    actions: bool,
    shown: Mutex<Vec<ShownNotice>>,
    closed: Mutex<Vec<u32>>,
}

#[async_trait]
impl NoticeBus for FakeBus {
    async fn has_actions(&self) -> bool {
        self.actions
    }
    async fn show(&self, n: &Notification, actions: &[(&str, &str)]) -> Option<u32> {
        let mut shown = self.shown.lock().unwrap();
        shown.push((n.body.clone(), actions.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect()));
        Some(100 + shown.len() as u32)
    }
    async fn close(&self, id: u32) {
        self.closed.lock().unwrap().push(id);
    }
}

fn card(id: &str) -> ApprovalRequest {
    ApprovalRequest { request_id: id.into(), ..super::tests::card() }
}

fn press(id: u32, key: &str) -> Signal {
    Signal::Action { id, key: key.into() }
}

#[tokio::test]
async fn the_buttons_are_open_and_deny_and_never_allow_and_a_desktop_without_them_gets_the_plain_notice() {
    let (bus, b) = (FakeBus { actions: true, ..FakeBus::default() }, Buttons::default());
    assert_eq!(b.show(&bus, &notification(&card("r1")), "r1").await, Shown::Buttons(101));
    let shown = bus.shown.lock().unwrap().clone();
    assert_eq!(shown[0].1, vec![("open".to_string(), "Open".to_string()), ("deny".to_string(), "Deny".to_string())]);
    assert_eq!(ACTIONS.len(), 2);
    assert!(ACTIONS.iter().all(|(k, l)| !k.to_lowercase().contains("allow") && !l.to_lowercase().contains("allow") && !l.to_lowercase().contains("approve")));
    assert!(!shown[0].0.contains("ssh"), "the text is the plain notice's: no command");
    let plain = FakeBus::default();
    assert_eq!(b.show(&plain, &notification(&card("r2")), "r2").await, Shown::Plain);
    assert!(plain.shown.lock().unwrap().is_empty(), "no notice with buttons where the server has none");
    // A key the notice never had does nothing, an "allow" least of all.
    assert_eq!(b.signal(press(101, "allow")), None);
    assert_eq!(b.signal(press(101, "default")), None);
}

#[tokio::test(start_paused = true)]
async fn deny_denies_the_card_of_its_notice_once_through_the_card_route_and_open_answers_nothing() {
    let (tx, _rx) = tokio::sync::broadcast::channel(16);
    let broker = PermissionBroker::new(tx, Duration::from_secs(3600));
    let (b1, b2) = (broker.clone(), broker.clone());
    let first = tokio::spawn(async move { b1.request_via(card("r1"), &CancellationToken::new()).await });
    let second = tokio::spawn(async move { b2.request_via(card("r2"), &CancellationToken::new()).await });
    while broker.pending().len() < 2 {
        tokio::task::yield_now().await;
    }
    let (bus, b) = (FakeBus { actions: true, ..FakeBus::default() }, Buttons::default());
    let n1 = match b.show(&bus, &notification(&card("r1")), "r1").await {
        Shown::Buttons(id) => id,
        Shown::Plain => panic!("buttons"),
    };
    let n2 = match b.show(&bus, &notification(&card("r2")), "r2").await {
        Shown::Buttons(id) => id,
        Shown::Plain => panic!("buttons"),
    };
    // Open: the window opens, nothing is answered, and the notice still denies afterwards.
    assert_eq!(b.signal(press(n1, OPEN)), Some(Press::Open));
    assert_eq!(broker.pending().len(), 2);
    // A Deny for a notice that is not ours does nothing.
    assert_eq!(b.signal(press(999, DENY)), None);
    // Deny on the first notice: the first card, by the card route, once.
    let Some(Press::Deny(id)) = b.signal(press(n1, DENY)) else { panic!("a deny") };
    assert_eq!(id, "r1");
    assert!(deny(&broker, &id));
    assert_eq!(first.await.unwrap(), (ApprovalDecision::Deny { reason: Some(DENIED.into()) }, ApprovalVia::Click), "the card route: a click");
    assert_eq!(broker.pending().iter().map(|c| c.request_id.as_str()).collect::<Vec<_>>(), ["r2"], "the other card still waits");
    assert_eq!(b.signal(press(n1, DENY)), None, "a second Deny does nothing");
    assert!(!deny(&broker, "r1"), "and the card route would refuse it too");
    // The second card is answered in the window: its notice is taken away, and its Deny does nothing any more.
    assert!(broker.resolve("r2", ApprovalDecision::AllowOnce, ApprovalVia::Click));
    assert_eq!(b.answered("r2"), Some(n2));
    assert_eq!(b.signal(press(n2, DENY)), None);
    assert_eq!(second.await.unwrap().0, ApprovalDecision::AllowOnce);
    assert_eq!(b.answered("r1"), None, "nothing left to take away");
}

#[tokio::test]
async fn a_notice_the_owner_closed_presses_nothing_and_the_card_waits() {
    let (bus, b) = (FakeBus { actions: true, ..FakeBus::default() }, Buttons::default());
    let Shown::Buttons(id) = b.show(&bus, &notification(&card("r1")), "r1").await else { panic!("buttons") };
    assert_eq!(b.signal(Signal::Closed { id }), None);
    assert_eq!(b.signal(press(id, DENY)), None);
    assert_eq!(b.signal(press(id, OPEN)), None);
}
