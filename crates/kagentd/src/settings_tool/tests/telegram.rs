//! The Telegram section and the agent.

use super::*;

/// Security (bots.md section 4.1): the line for a card nobody answered sends a kind and an id to Telegram; the agent cannot switch it on or
/// move its limit, as with every key of the `telegram` section.
#[tokio::test]
async fn the_line_for_an_unanswered_card_is_the_owners_to_switch_on() {
    assert!(keys::is_protected("telegram.notifyUnanswered") && keys::is_protected("telegram.unansweredAfterMin"));
    let h = host();
    let t = tool(&h);
    for (key, value) in [("telegram.notifyUnanswered", json!(true)), ("telegram.unansweredAfterMin", json!(1)), ("telegram", json!({"notifyUnanswered": true}))] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
    }
    assert!(!h.settings().telegram_config().notify_unanswered);
    assert_eq!(h.settings().telegram_config().unanswered_after_min, 15);
}
