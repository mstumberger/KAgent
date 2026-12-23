//! A card nobody answered (bots.md section 4.1): one line past the limit, once, without the card's content.

use super::*;
use crate::bots::agent::CARD_IN_WINDOW;
use crate::bots::unanswered::Source;
use kagent_core::permission::AgentAsk;

const PLANTED: &str = "ZZ-plant-9731";

fn is_line(text: &str) -> bool {
    text.starts_with("A card ")
}

fn lines(r: &Rig) -> Vec<String> {
    r.api.texts().into_iter().filter(|t| is_line(t)).collect()
}

/// A card that is pending and announced to the bot.
fn raise(r: &Rig, c: ApprovalRequest) {
    r.agent.pending.lock().unwrap().push(c.clone());
    r.events.send(AgentEvent::ApprovalRequested(c)).unwrap();
}

#[tokio::test]
async fn a_card_past_the_limit_sends_exactly_one_line_with_its_kind_the_time_and_its_short_id() {
    let r = rig().await.paired(json!({"notifyUnanswered": true, "unansweredAfterMin": 20})).await;
    r.agent.sources.lock().unwrap().push(("s1".into(), Source::Worker));
    raise(&r, card("req-0123456789", false, false));
    assert!(r.api.until(|s| is_line(&s.text)).await, "{:?}", r.api.sent());
    r.settle().await;
    assert_eq!(lines(&r), ["A card from a worker has waited over 20 min for your answer (id req-0123). Answer it in KAgent; nothing happens until you do."]);
    assert!(r.clock.sleeps().contains(&Duration::from_secs(20 * 60)), "the limit is waited on the daemon's clock: {:?}", r.clock.sleeps());
    assert_eq!(r.cards(), 0, "a notice, no buttons: the card is answered in the window");
    // Another event of the same card (or the same card raised again) is not told again.
    r.events.send(AgentEvent::ApprovalRequested(card("req-0123456789", false, false))).unwrap();
    r.settle().await;
    assert_eq!(lines(&r).len(), 1);
}

#[tokio::test]
async fn the_same_card_is_never_told_twice_also_after_a_restart() {
    let r = rig().await.paired(json!({"notifyUnanswered": true})).await;
    raise(&r, card("req-restart-1", false, false));
    assert!(r.api.until(|s| is_line(&s.text)).await);
    r.settle().await;
    let dir = r.dir;
    let again = rig_in(FakeAgent::default(), dir).await;
    ok(again.bots.patch(json!({"enabled": true, "notifyUnanswered": true})));
    again.start();
    assert!(eventually(|| again.bots.known().status == PollState::Polling).await);
    raise(&again, card("req-restart-1", false, false));
    again.settle().await;
    assert!(again.clock.sleeps().iter().any(|d| *d == Duration::from_secs(15 * 60)), "the card did wait");
    assert!(lines(&again).is_empty(), "{:?}", again.api.sent());
    raise(&again, card("req-restart-2", false, false));
    assert!(again.api.until(|s| is_line(&s.text)).await, "another card is told: {:?}", again.api.sent());
}

#[tokio::test]
async fn a_card_answered_before_the_limit_sends_nothing() {
    let r = rig().await.paired(json!({"notifyUnanswered": true})).await;
    r.clock.hold(true);
    raise(&r, card("req-answered", false, false));
    r.settle().await;
    r.agent.pending.lock().unwrap().clear();
    r.events.send(AgentEvent::ApprovalResolved { request_id: "req-answered".into(), decision: "allowOnce".into() }).unwrap();
    r.clock.release();
    r.settle().await;
    r.clock.release();
    r.settle().await;
    assert!(lines(&r).is_empty(), "{:?}", r.api.sent());
}

#[tokio::test]
async fn it_is_off_by_default_and_sends_nothing_when_nobody_is_paired() {
    let r = rig().await.paired(json!({})).await;
    raise(&r, card("req-off", false, false));
    r.settle().await;
    assert!(lines(&r).is_empty() && !r.clock.sleeps().contains(&Duration::from_secs(15 * 60)), "off: not even a wait: {:?}", r.clock.sleeps());
    // Switched on, then the owner unpairs while the card waits.
    ok(r.bots.patch(json!({"notifyUnanswered": true})));
    r.clock.hold(true);
    raise(&r, card("req-unpaired", false, false));
    r.settle().await;
    r.bots.unpair().unwrap();
    r.clock.release();
    r.settle().await;
    r.clock.release();
    r.settle().await;
    assert!(lines(&r).is_empty());
}

#[tokio::test]
async fn the_line_holds_none_of_the_content_of_the_card() {
    let r = rig().await.paired(json!({"notifyUnanswered": true})).await;
    let mut c = card("req-secret-77", false, false);
    c.input = json!({"command": format!("cat /home/owner/{PLANTED}/key.pem"), "question": format!("password is {PLANTED}"), "path": format!("/home/owner/{PLANTED}/key.pem")});
    c.summary = format!("read /home/owner/{PLANTED}/key.pem");
    c.reason = format!("needs {PLANTED}");
    c.preview = Some(format!("diff of {PLANTED}"));
    c.agent = Some(AgentAsk { name: format!("agent-{PLANTED}"), reason: format!("because {PLANTED}"), token_id: format!("tok-{PLANTED}"), proposal_id: format!("prop-{PLANTED}") });
    raise(&r, c);
    assert!(r.api.until(|s| is_line(&s.text)).await);
    r.settle().await;
    assert_eq!(lines(&r), ["A card from an outside agent has waited over 15 min for your answer (id req-secr). Answer it in KAgent; nothing happens until you do."]);
    let all = format!("{:?}", r.api.sent());
    assert!(!all.contains(PLANTED) && !all.contains("key.pem") && !all.contains("cat "), "{all}");
}

#[tokio::test]
async fn a_card_of_a_ruled_project_gets_only_the_sentence_of_the_window() {
    let r = rig().await.paired(json!({"notifyUnanswered": true})).await;
    r.agent.withheld.lock().unwrap().push("acme".into());
    let mut c = card("req-ruled-1", false, false);
    c.session_id = "acme".into();
    c.summary = "web_search acme merger with globex".into();
    raise(&r, c);
    assert!(r.api.until(|s| s.text == CARD_IN_WINDOW).await, "{:?}", r.api.sent());
    r.settle().await;
    assert_eq!(r.api.texts().iter().filter(|t| t.as_str() == CARD_IN_WINDOW).count(), 1);
    assert!(lines(&r).is_empty(), "no kind, no id, no minutes for a ruled project");
    assert!(r.api.texts().iter().all(|t| !t.contains("globex") && !t.contains("req-ruled")));
}

#[tokio::test]
async fn a_card_the_chat_already_has_gets_no_second_line() {
    // Forwarded with its buttons after 5 s: the 15 minute limit adds nothing.
    let r = rig().await.paired(json!({"notifyUnanswered": true, "forwardApprovals": true, "approvalForwardSec": 5})).await;
    raise(&r, card("req-fwd", false, false));
    assert!(r.api.until(|s| s.keyboard.is_some()).await);
    r.settle().await;
    assert!(lines(&r).is_empty(), "{:?}", r.api.texts());
    // A plan card never goes to the phone, so it is the one that gets the line.
    let mut plan = plan_card("req-plan");
    plan.session_id = "s2".into();
    raise(&r, plan);
    assert!(r.api.until(|s| is_line(&s.text)).await, "{:?}", r.api.texts());
}

#[tokio::test]
async fn a_burst_is_bounded_to_three_lines_and_one_more_line() {
    let r = rig().await.paired(json!({"notifyUnanswered": true})).await;
    r.clock.hold(true);
    for n in 0..6 {
        raise(&r, card(&format!("burst-{n}-xxxxxxxx"), false, false));
    }
    r.settle().await;
    r.clock.release();
    r.settle().await;
    r.clock.release();
    assert!(r.api.until(|s| s.text.starts_with("and 3 more cards")).await, "{:?}", r.api.texts());
    r.settle().await;
    let texts = r.api.texts();
    assert_eq!(lines(&r).len(), 3, "{texts:?}");
    assert_eq!(texts.iter().filter(|t| t.starts_with("and ")).count(), 1, "{texts:?}");
    assert_eq!(texts.last().unwrap(), "and 3 more cards wait for you in KAgent.");
    // All six are told: a later event of any of them sends nothing.
    r.clock.hold(false);
    raise(&r, card("burst-5-xxxxxxxx", false, false));
    r.settle().await;
    assert_eq!(r.api.texts().len(), texts.len());
}

#[tokio::test]
async fn the_limit_has_bounds_and_the_keys_are_taken_by_the_bots_route() {
    let r = rig().await;
    for min in [0, 1441] {
        let (status, _, message) = refusal(r.bots.patch(json!({"unansweredAfterMin": min})));
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(message.contains("unansweredAfterMin must be between 1 and 1440"), "{message}");
    }
    ok(r.bots.patch(json!({"unansweredAfterMin": 1, "notifyUnanswered": true})));
    ok(r.bots.patch(json!({"unansweredAfterMin": 1440})));
    assert_eq!(r.bots.section().unanswered_after_min, 1440);
}

fn told(r: &Rig) -> Vec<String> {
    r.api.texts().into_iter().filter(|t| is_line(t) || t.starts_with("and ") || t.contains(" wait for you in KAgent.") || t.contains(" waits for you in KAgent.")).collect()
}

/// Let the sleeps that wait go on, twice (the limit of the cards, then the gathering), the way a person would watch the clock.
async fn pass(r: &Rig) {
    r.settle().await;
    r.clock.release();
    r.settle().await;
}

#[tokio::test]
async fn a_steady_stream_of_cards_is_told_at_most_six_messages_an_hour_five_minutes_apart_and_the_rest_is_counted() {
    let r = rig().await.paired(json!({"notifyUnanswered": true, "unansweredAfterMin": 1})).await;
    r.clock.hold(true);
    // Round 1: 60 cards at once -> 3 lines and the count of the other 57.
    for n in 0..60 {
        raise(&r, card(&format!("steady-a{n:02}-xxxxxxxx"), false, false));
    }
    pass(&r).await;
    pass(&r).await;
    assert!(r.api.until(|s| s.text.starts_with("and 57 more cards")).await, "{:?}", told(&r));
    assert_eq!(told(&r).len(), 4);
    // Round 2, one minute later: the gathering waits for the five minutes (240 s more), then only 2 of the 6 messages of the hour are left.
    for n in 0..5 {
        raise(&r, card(&format!("steady-b{n}-xxxxxxxx"), false, false));
    }
    pass(&r).await;
    assert!(r.clock.sleeps().contains(&Duration::from_secs(240)), "{:?}", r.clock.sleeps());
    assert_eq!(told(&r).len(), 4, "nothing before the five minutes are over");
    pass(&r).await;
    assert!(r.api.until(|s| s.text == "and 4 more cards wait for you in KAgent.").await, "{:?}", told(&r));
    assert_eq!(told(&r).len(), 6, "{:?}", told(&r));
    // Round 3: the hour's budget is used, so the cards are held, not dropped: the wait ends when the first message is an hour old.
    for n in 0..3 {
        raise(&r, card(&format!("steady-c{n}-xxxxxxxx"), false, false));
    }
    pass(&r).await;
    pass(&r).await;
    assert_eq!(told(&r).len(), 6, "no seventh message in the hour: {:?}", told(&r));
    // Every waiting card moves the shared fake clock by its own sleep, so only the range is exact: the rest of the hour, well over half of it.
    let wait = *r.clock.sleeps().last().unwrap();
    assert!(wait > Duration::from_secs(1800) && wait < Duration::from_secs(3600), "{:?}", r.clock.sleeps());
    pass(&r).await;
    assert!(r.api.until(|s| s.text.contains("id steady-c")).await, "{:?}", told(&r));
    r.settle().await;
    assert_eq!(told(&r).len(), 9, "the three held cards go out when the hour has room: {:?}", told(&r));
}

#[tokio::test]
async fn a_card_answered_while_it_waits_ends_its_wait_and_keeps_nothing() {
    let r = rig().await.paired(json!({"notifyUnanswered": true})).await;
    r.clock.hold(true);
    for n in 0..20 {
        raise(&r, card(&format!("live-{n}-xxxxxxxx"), false, false));
    }
    r.settle().await;
    assert_eq!(r.bots.unanswered.waiting(), 20, "one live wait per card that waits");
    r.agent.pending.lock().unwrap().clear();
    for n in 0..20 {
        r.events.send(AgentEvent::ApprovalResolved { request_id: format!("live-{n}-xxxxxxxx"), decision: "allowOnce".into() }).unwrap();
    }
    r.settle().await;
    assert!(eventually(|| r.bots.unanswered.waiting() == 0).await, "the waits ended without the clock moving: {}", r.bots.unanswered.waiting());
    assert!(told(&r).is_empty());
}

#[tokio::test]
async fn a_card_whose_kind_cannot_be_told_is_named_as_a_card_without_a_kind() {
    let r = rig().await.paired(json!({"notifyUnanswered": true})).await;
    r.agent.sources.lock().unwrap().push(("s1".into(), Source::Unknown));
    raise(&r, card("req-unknown-1", false, false));
    assert!(r.api.until(|s| is_line(&s.text)).await);
    r.settle().await;
    assert_eq!(lines(&r), ["A card has waited over 15 min for your answer (id req-unkn). Answer it in KAgent; nothing happens until you do."]);
}
