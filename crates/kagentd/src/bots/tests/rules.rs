//! A project's rule on Telegram (routes.md section 12.12.5): a card of a ruled conversation never goes to the chat, not forwarded and
//! not asked there; the chat is told only that something waits in the window. A conversation without a rule is as before.

use super::*;
use crate::bots::agent::CARD_IN_WINDOW;

#[tokio::test]
async fn a_card_of_a_ruled_conversation_stays_in_the_window_and_the_chat_is_told_only_that() {
    let r = rig().await.paired(json!({"forwardApprovals": true, "approvalForwardSec": 5})).await;
    r.agent.withheld.lock().unwrap().push("acme".into());
    // Forwarded after its delay: not the card, only the sentence.
    let mut ruled = card("r1", false, false);
    ruled.session_id = "acme".into();
    ruled.summary = "web_search acme merger with globex".into();
    r.agent.pending.lock().unwrap().push(ruled.clone());
    r.events.send(AgentEvent::ApprovalRequested(ruled)).unwrap();
    assert!(r.api.until(|s| s.text == CARD_IN_WINDOW).await, "{:?}", r.api.sent());
    assert_eq!(r.cards(), 0, "no buttons");
    assert!(r.api.texts().iter().all(|t| !t.contains("globex") && !t.contains("web_search")), "{:?}", r.api.texts());
    // A card of a conversation with no rule goes as before.
    r.agent.pending.lock().unwrap().push(card("p1", false, false));
    r.events.send(AgentEvent::ApprovalRequested(card("p1", false, false))).unwrap();
    assert!(r.api.until(|s| s.keyboard.is_some()).await, "{:?}", r.api.sent());
}

#[tokio::test]
async fn a_ruled_conversation_started_from_telegram_is_not_asked_there_either() {
    let r = rig().await.paired(json!({})).await;
    r.clock.hold(true);
    r.agent.running.store(true, std::sync::atomic::Ordering::SeqCst);
    r.api.update(text(2, 42, "look up the merger"));
    assert!(r.api.until(|s| s.text == "Working on it...").await);
    r.agent.withheld.lock().unwrap().push("s1".into());
    let mut asked = card("a1", true, false);
    asked.summary = "web_search acme merger with globex".into();
    r.agent.pending.lock().unwrap().push(asked.clone());
    r.events.send(AgentEvent::ApprovalRequested(asked)).unwrap();
    assert!(r.api.until(|s| s.text == CARD_IN_WINDOW).await, "{:?}", r.api.sent());
    assert_eq!(r.cards(), 0);
    assert!(r.api.texts().iter().all(|t| !t.contains("globex")));
}
