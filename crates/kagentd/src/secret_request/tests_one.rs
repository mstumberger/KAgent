//! One card a conversation, in the order asked, and a stored value that is read back (secret-request.md section 4).

use std::time::Duration;

use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::tests::{bench_waiting, card, VALUE};
use super::*;
use kagent_core::tool::Tool;

/// Two calls of one answer of the model run side by side: the second gets no card, so what the owner types for the first can
/// never go under the second's name. Another conversation has its own card, and the cards are listed in the order asked.
#[tokio::test]
async fn a_second_request_of_a_conversation_is_refused_while_one_waits() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    let (r, chat) = (b.requests.clone(), b.chat.clone());
    let first = tokio::spawn(async move { r.ask(&chat, "one", "why", &CancellationToken::new()).await });
    let (id, _) = card(&mut b.events).await;
    assert_eq!(b.requests.ask(&b.chat, "two", "why", &CancellationToken::new()).await, Asked::Busy);
    assert_eq!(b.requests.ask(&b.chat, "one", "again", &CancellationToken::new()).await, Asked::Busy, "nor a second card for the same name");
    assert_eq!(b.tool.call(json!({"name": "two", "reason": "why"}), b.ctx(&b.chat)).await.unwrap().content, super::tool::BUSY);
    assert!(b.events.try_recv().is_err(), "no event of a second card");
    for n in 0..8 {
        let (r, other) = (b.requests.clone(), format!("other-{n}"));
        tokio::spawn(async move { r.ask(&other, &format!("name-{n}"), "why", &CancellationToken::new()).await });
        card(&mut b.events).await;
    }
    let listed: Vec<String> = b.requests.pending().iter().map(|c| c["sessionId"].as_str().unwrap().to_string()).collect();
    let wanted: Vec<String> = std::iter::once(b.chat.clone()).chain((0..8).map(|n| format!("other-{n}"))).collect();
    assert_eq!(listed, wanted, "in the order they were asked");
    b.requests.answer(&id, VALUE.as_bytes()).unwrap();
    assert_eq!(first.await.unwrap(), Asked::Stored);
    // The first has ended: the conversation can be asked again.
    let (r, chat) = (b.requests.clone(), b.chat.clone());
    tokio::spawn(async move { r.ask(&chat, "two", "why", &CancellationToken::new()).await });
    loop {
        let (_, state) = card(&mut b.events).await;
        if state == "asked" {
            break;
        }
    }
}

/// A keyring that says "stored" and gives back something else: the tool says failed and the window is told.
#[tokio::test]
async fn a_value_the_keyring_does_not_give_back_is_not_stored() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    b.vault.garbles.store(true, std::sync::atomic::Ordering::SeqCst);
    let (r, chat) = (b.requests.clone(), b.chat.clone());
    let asked = tokio::spawn(async move { r.ask(&chat, "shop-api", "why", &CancellationToken::new()).await });
    let (id, _) = card(&mut b.events).await;
    b.requests.answer(&id, VALUE.as_bytes()).unwrap();
    assert_eq!(asked.await.unwrap(), Asked::Failed);
    assert_eq!(card(&mut b.events).await.1, "failed");
    // The keyring was told to store it, so it may hold it: the record says so.
    let log = std::fs::read_to_string(b.dir.path().join("audit.jsonl")).unwrap_or_default();
    assert!(log.contains("store not confirmed") && !log.contains(VALUE), "{log}");
}

/// Two conversations that ask for one name: the second gets no card, which would not say that it replaces.
#[tokio::test]
async fn a_name_that_waits_is_not_asked_for_in_another_conversation() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    let r = b.requests.clone();
    tokio::spawn(async move { r.ask("one", "shop-api", "why", &CancellationToken::new()).await });
    card(&mut b.events).await;
    assert_eq!(b.requests.ask("two", "shop-api", "why", &CancellationToken::new()).await, Asked::Busy);
}

/// The name is in the keyring's label, and the call has time for the owner and for the keyring's store.
#[test]
fn the_label_names_the_secret_and_the_call_outlasts_the_store() {
    assert_eq!(item("shop-api", "v").label, "KAgent secret for the agent: shop-api");
    assert_ne!(item("a", "v").label, item("b", "v").label);
    assert_eq!(super::tool::limit_ms(WAIT), (300 + 120 + 30) * 1000);
}

/// A keyring that waits to be unlocked does not hold the typed value for ever.
#[tokio::test(start_paused = true)]
async fn a_keyring_that_never_answers_ends_as_failed_after_its_limit() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    b.vault.slow_ms.store(3_600_000, std::sync::atomic::Ordering::SeqCst);
    let (r, chat) = (b.requests.clone(), b.chat.clone());
    let asked = tokio::spawn(async move { r.ask(&chat, "shop-api", "why", &CancellationToken::new()).await });
    let (id, _) = card(&mut b.events).await;
    b.requests.answer(&id, VALUE.as_bytes()).unwrap();
    assert_eq!(asked.await.unwrap(), Asked::Failed);
    assert!(b.vault.kept.lock().unwrap().is_empty());
    // The keyring was asked and did not confirm in time: the record says so.
    let log = std::fs::read_to_string(b.dir.path().join("audit.jsonl")).unwrap_or_default();
    assert!(log.contains("store not confirmed") && !log.contains(VALUE), "{log}");
}

/// The owner's Stop while the keyring stores drops the call and its card; the name stays taken until the store has ended.
#[tokio::test(start_paused = true)]
async fn a_stop_during_a_store_keeps_the_name_until_the_store_ends() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    b.vault.slow_ms.store(3_600_000, std::sync::atomic::Ordering::SeqCst);
    let (r, chat) = (b.requests.clone(), b.chat.clone());
    let asked = tokio::spawn(async move { r.ask(&chat, "shop-api", "why", &CancellationToken::new()).await });
    let (id, _) = card(&mut b.events).await;
    b.requests.answer(&id, VALUE.as_bytes()).unwrap();
    // While the store runs, the owner's Stop drops the call: the name stays taken, so no second card can miss "replace".
    tokio::time::sleep(Duration::from_secs(1)).await;
    asked.abort();
    let _ = asked.await;
    assert_eq!(b.requests.ask("another", "shop-api", "why", &CancellationToken::new()).await, Asked::Busy);
    // The store ends at its limit: the record says that the keyring was asked and did not confirm, and the name is free.
    tokio::time::sleep(Duration::from_secs(121)).await;
    assert!(b.vault.kept.lock().unwrap().is_empty());
    let log = std::fs::read_to_string(b.dir.path().join("audit.jsonl")).unwrap_or_default();
    assert!(log.contains("store not confirmed") && !log.contains(VALUE), "{log}");
    let r = b.requests.clone();
    let again = tokio::spawn(async move { r.ask("another", "shop-api", "why", &CancellationToken::new()).await });
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(b.requests.pending().len(), 1, "the name can be asked for again");
    again.abort();
}

/// Both tools tell the requests what turn a call is of when the agent assesses it: without that no call is the owner's.
#[tokio::test]
async fn both_tools_keep_whose_turn_a_call_is_of_when_it_is_assessed() {
    use kagent_core::permission::Origin;
    let b = bench_waiting(false, Duration::from_secs(60)).await;
    let site = |call: &'static str, started_by| kagent_core::tool::CallSite { session_id: "s", call_id: call, origin: Origin::Chat, started_by };
    assert!(!b.requests.owners_own("s", "run-1") && !b.requests.owners_own("s", "ask-1"));
    b.run.assess_for(&json!({"command": "true", "secrets": {"A": "secret:a"}}), &site("run-1", None));
    b.tool.assess_for(&json!({"name": "a", "reason": "why"}), &site("ask-1", None));
    b.run.assess_for(&json!({"command": "true", "secrets": {"A": "secret:a"}}), &site("run-2", Some("a turn a report started")));
    assert!(b.requests.owners_own("s", "run-1") && b.requests.owners_own("s", "ask-1") && !b.requests.owners_own("s", "run-2"));
}
