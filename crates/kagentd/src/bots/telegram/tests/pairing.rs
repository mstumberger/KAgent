//! The pairing of the chat: the code table and the lock after five wrong codes (moved from tests.rs).

use super::*;

/// Scenario S29 item 1: the pairing table. Nothing but the pairing itself is ever answered (bots.md section 2).
#[tokio::test]
async fn a_wrong_an_expired_or_a_used_code_does_not_pair_and_nobody_but_the_owner_is_answered() {
    let r = with(FakeAgent::default());
    r.bot.set_username("kagent_bot");
    // Nothing is paired and no code waits: a message is dropped before anything else, with no answer.
    r.bot.handle(&text(1, CHAT, "hello?"), now(0)).await;
    r.bot.handle(&text(2, CHAT, "/start 000000"), now(0)).await;
    r.bot.handle(&text(3, CHAT, "/start"), now(0)).await;
    assert!(r.api.sent().is_empty() && r.agent.sends().is_empty(), "no hint that a bot is here: {:?}", r.api.sent());

    let code = r.bot.ask_code(now(0));
    let wrong = if code.code == "000000" { "111111" } else { "000000" };
    r.bot.handle(&text(4, CHAT, &format!("/start {wrong}")), now(60)).await;
    assert!(r.api.sent().is_empty(), "a wrong code is not answered");
    assert!(r.bot.code(now(60)).is_some(), "a wrong code does not use the right one up");
    assert!(r.bot.paired().is_none());

    // Expired: ten minutes and a second later (the clock is the test's).
    r.bot.handle(&text(5, CHAT, &format!("/start {}", code.code)), now(601)).await;
    assert!(r.api.sent().is_empty(), "an expired code is not answered");
    assert!(r.bot.code(now(601)).is_none() && r.bot.paired().is_none());

    // The first private chat with the right code pairs; the code is used up.
    let code = r.bot.ask_code(now(700));
    r.bot.handle(&text(6, 77, &format!("/start {}", code.code)), now(705)).await;
    assert!(r.api.texts()[0].starts_with("Paired. This chat now talks to KAgent."), "{}", r.api.texts()[0]);
    assert_eq!(r.bot.paired().map(|p| (p.chat_id, p.user_id, p.first_name)), Some((77, 77, "Marko".to_string())));
    assert_eq!(Pairing::load(r.dir.path()).map(|p| p.chat_id), Some(77), "the pairing is on disk, for the next start");
    assert_eq!(Bot::new(r.api.clone(), r.agent.clone(), GateClock::new(), r.dir.path()).restore().map(|p| p.chat_id), Some(77));

    // Paired: another chat is dropped before anything else, even with the code.
    *r.agent.status.lock().unwrap() = Status { doctor: Some(91), open_alerts: 2, running: 1, runs: 0 };
    r.bot.handle(&text(7, 78, &format!("/start {}", code.code)), now(706)).await;
    assert_eq!(r.api.sent().len(), 1, "a second chat gets no answer");
    // `/start` in the paired chat answers with the status.
    r.bot.handle(&text(8, 77, "/start"), now(707)).await;
    let reply = &r.api.texts()[1];
    assert!(reply.starts_with("Paired with @kagent_bot since ") && reply.ends_with("\nHealth: 91/100\nOpen alerts: 2\nRunning turns: 1"), "{reply}");
    assert!(r.bot.code(now(707)).is_none(), "the code went the moment it was right");

    // Unpair forgets the chat and the file.
    r.bot.unpair().unwrap();
    assert!(r.bot.paired().is_none() && !Pairing::path(r.dir.path()).exists());
}

/// Decision of 2026-11-27 (bots.md section 2): five wrong codes make a new code and lock
/// pairing for ten minutes; then the new code pairs.
#[tokio::test]
async fn five_wrong_codes_make_a_new_code_and_lock_pairing_for_ten_minutes() {
    let r = with(FakeAgent::default());
    let old = r.bot.ask_code(now(0));
    let wrong = if old.code == "000000" { "111111" } else { "000000" };
    for i in 0..WRONG_CODES - 1 {
        r.bot.handle(&text(i64::from(i) + 1, CHAT, &format!("/start {wrong}")), now(10)).await;
    }
    assert!(r.bot.pairing_locked_until(now(10)).is_none(), "four wrong codes do not lock");
    r.bot.handle(&text(10, CHAT, &format!("/start {wrong}")), now(20)).await;
    assert_eq!(r.bot.pairing_locked_until(now(20)), Some(now(20) + PAIRING_LOCK));
    let fresh = r.bot.code(now(20)).expect("a new code waits");
    assert_eq!(fresh.expires_at, now(20) + PAIRING_LOCK + CODE_TTL, "good for ten minutes after the lock");

    // Locked: not even the right code is looked at.
    r.bot.handle(&text(11, CHAT, &format!("/start {}", fresh.code)), now(300)).await;
    assert!(r.bot.paired().is_none());
    // The old code is gone even after the lock.
    if old.code != fresh.code {
        r.bot.handle(&text(12, CHAT, &format!("/start {}", old.code)), now(621)).await;
        assert!(r.bot.paired().is_none(), "the code before the lock pairs nothing");
    }
    // After the lock, the new code pairs.
    r.bot.handle(&text(13, CHAT, &format!("/start {}", fresh.code)), now(625)).await;
    assert_eq!(r.bot.paired().map(|p| p.chat_id), Some(CHAT), "{:?}", r.api.texts());
    assert_eq!(r.api.sent().len(), 1, "only the pairing itself was ever answered: {:?}", r.api.texts());
}
