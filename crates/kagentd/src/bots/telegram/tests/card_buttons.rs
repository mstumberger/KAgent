//! The approval cards of the bot: the buttons, Allow once and Deny, and the expiry of a button (moved from tests.rs).

use super::*;

fn allow_deny(request: &str) -> Vec<Vec<(String, Action)>> {
    vec![vec![
        ("Allow once".to_string(), Action::Approval { request: request.into(), allow: true }),
        ("Deny".to_string(), Action::Approval { request: request.into(), allow: false }),
    ]]
}

/// Scenario S29 item 4: Allow once resolves the card; a press that stands for nothing does nothing.
#[tokio::test]
async fn allow_once_and_deny_answer_a_card_the_bot_sent_and_nothing_else() {
    let r = paired();
    let request = "6f1c2a0e-9b7d-4c3e-8a2f-0d1e2f3a4b5c";
    let answered = |n: usize| r.api.answered.lock().unwrap()[n].1.clone();
    // A press of a button the bot never made: nothing happens.
    r.bot.handle(&press(1, CHAT, 500, &format!("a:{request}:allow")), now(0)).await;
    r.bot.handle(&press(2, CHAT, 500, "t:00000000000000000000"), now(0)).await;
    assert_eq!((answered(0).as_deref(), answered(1).as_deref()), (Some("This button has expired."), Some("This button has expired.")));
    assert!(r.agent.resolved().is_empty() && r.api.sent().is_empty());

    // A card the bot sent: Allow once resolves it and the message shows it.
    r.agent.pending.lock().unwrap().push(card(request, false, false));
    r.bot.card(CHAT, request, "KAgent needs your approval\n\nTool: shell", allow_deny(request)).await.unwrap();
    let message = r.api.last_id();
    let (allow, deny) = (last_data(&r.api, "Allow once").unwrap(), last_data(&r.api, "Deny").unwrap());
    // Another message's id, another chat: the token is for this message in this chat.
    r.bot.handle(&press(3, CHAT, message + 5, &allow), now(0)).await;
    assert_eq!(answered(2).as_deref(), Some("This button has expired."));
    assert!(r.agent.resolved().is_empty(), "a button under another message does nothing");
    r.bot.handle(&press(4, CHAT, message, &allow), now(0)).await;
    assert_eq!(r.agent.resolved(), [(request.to_string(), ApprovalDecision::AllowOnce)]);
    assert_eq!(r.api.texts()[1..], ["KAgent needs your approval\n\nTool: shell\n\nAllowed once from Telegram."]);
    assert_eq!(answered(3).as_deref(), Some("Allowed once"));
    // Replayed, either button: the token was used up, nothing is resolved twice, nothing is edited.
    for (id, data) in [(5, &allow), (6, &deny)] {
        r.bot.handle(&press(id, CHAT, message, data), now(0)).await;
    }
    assert_eq!((answered(4).as_deref(), answered(5).as_deref(), r.api.sent().len(), r.agent.resolved().len()), (Some("This button has expired."), Some("This button has expired."), 2, 1));

    // Deny.
    r.agent.pending.lock().unwrap().push(card("r2", false, false));
    r.bot.card(CHAT, "r2", "card two", allow_deny("r2")).await.unwrap();
    r.bot.handle(&press(7, CHAT, r.api.last_id(), &last_data(&r.api, "Deny").unwrap()), now(0)).await;
    assert_eq!(r.agent.resolved()[1], ("r2".to_string(), ApprovalDecision::Deny { reason: Some("denied from Telegram".into()) }));
    assert_eq!(r.api.texts()[3], "card two\n\nDenied from Telegram.");

    // Acknowledge an alert the bot pushed.
    r.bot.card(CHAT, &cards::ack_key("alr_1"), "KAgent alert (high): hot", vec![vec![("Ack".to_string(), Action::Ack { alert: "alr_1".into() })]]).await.unwrap();
    r.bot.handle(&press(8, CHAT, r.api.last_id(), &last_data(&r.api, "Ack").unwrap()), now(0)).await;
    assert_eq!(*r.agent.acked.lock().unwrap(), ["alr_1".to_string()]);
    assert_eq!(r.api.texts()[5], "KAgent alert (high): hot\n\nAcknowledged from Telegram.");

    // A press from another chat is dropped before anything else, and so is one of a token made for this chat.
    let n = r.api.answered.lock().unwrap().len();
    r.bot.card(CHAT, "r5", "card five", allow_deny("r5")).await.unwrap();
    r.agent.pending.lock().unwrap().push(card("r5", false, false));
    let stolen = last_data(&r.api, "Allow once").unwrap();
    r.bot.handle(&press(9, 43, r.api.last_id(), &stolen), now(0)).await;
    assert_eq!((r.api.answered.lock().unwrap().len(), r.agent.resolved().len()), (n, 2), "a stranger's press gets nothing, not even an answer");

    // A card answered on the desktop a moment ago: its message keeps the buttons, and a press says so.
    r.bot.card(CHAT, "r4", "card four", allow_deny("r4")).await.unwrap();
    let allow4 = last_data(&r.api, "Allow once").unwrap();
    r.bot.card_gone("r4");
    r.bot.handle(&press(10, CHAT, r.api.last_id(), &allow4), now(0)).await;
    assert_eq!(r.api.answered.lock().unwrap()[n].1.as_deref(), Some("Already resolved"));
    assert_eq!(r.api.texts().last().unwrap(), "card four", "nothing is edited");
}

/// A token is good for its time only: the bot's clock decides.
#[tokio::test]
async fn a_button_expires() {
    let r = paired();
    r.agent.pending.lock().unwrap().push(card("r1", false, false));
    r.bot.card(CHAT, "r1", "card", allow_deny("r1")).await.unwrap();
    let allow = last_data(&r.api, "Allow once").unwrap();
    r._clock.advance(crate::bots::buttons::CARD_TTL + Duration::from_secs(1));
    r.bot.handle(&press(1, CHAT, r.api.last_id(), &allow), now(0)).await;
    assert_eq!(r.api.answered.lock().unwrap()[0].1.as_deref(), Some("This button has expired."));
    assert!(r.agent.resolved().is_empty());
}
