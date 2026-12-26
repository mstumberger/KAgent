//! Tests of the spoken confirmation in full control, moved from confirm_tests.rs.

use super::root_tests::root;
use super::*;

/// A VoiceConfirm whose permission mode is `full` while the flag is set (the session reads it at every answer and call).
fn in_full() -> (VoiceConfirm, Arc<std::sync::atomic::AtomicBool>) {
    let flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let f = flag.clone();
    (VoiceConfirm::with_full(Arc::new(move || f.load(std::sync::atomic::Ordering::SeqCst))), flag)
}

/// The owner's decision of 2026-12-16 and the session of 2026-12-06 (plans, part 1): in full a plain yes confirms a root action, the
/// question says "Say yes", and a word or two that is no answer (his name, "Allora") neither voids it nor his yes.
#[test]
fn in_full_a_plain_yes_confirms_a_root_action_and_a_filler_does_not_void_it() {
    let up = json!({"action": "upgrade"});
    let a = root("upgrade 185 packages (apt)");
    let t0 = Instant::now();
    let s = Duration::from_secs(1);
    for answer in ["Yes.", "Go ahead.", "Proceed.", "do it", "ok", "sure", "Ja."] {
        let (c, _) = in_full();
        let Step::Ask(v) = c.step("package", &up, &a, t0) else { panic!("asked") };
        assert_eq!(v["say"], "I want to do this: upgrade 185 packages (apt). Say yes to go ahead, or no.");
        said(&c);
        assert_eq!(c.hear_at(answer, t0 + s), Some(Answer::Yes), "{answer}");
        c.utterance_end();
        assert_eq!(c.step("package", &up, &a, t0 + 2 * s), Step::Run, "{answer}");
    }
    // "Allora." (a misheard word) in the first utterance after the question: the question still waits for his yes.
    let (c, _) = in_full();
    c.step("package", &up, &a, t0);
    said(&c);
    assert_eq!(c.hear_at("Allora.", t0 + s), None);
    c.utterance_end();
    assert!(c.asking(), "not void after a filler");
    assert_eq!(c.hear_at("go ahead", t0 + 2 * s), Some(Answer::Yes));
    c.utterance_end();
    // His name, or "I said yes", after his yes and before the repeated call: no "other words".
    assert_eq!(c.hear_at("Marko", t0 + 3 * s), None);
    assert_eq!(c.hear_at("I said yes.", t0 + 3 * s), None);
    assert_eq!(c.step("package", &up, &a, t0 + 4 * s), Step::Run, "the yes still runs it");
    // A real new request after the yes voids it, as before.
    let (c, _) = in_full();
    c.step("package", &up, &a, t0);
    said(&c);
    c.hear_at("yes", t0 + s);
    c.utterance_end();
    c.hear_at("open the browser and show the weather", t0 + 2 * s);
    assert!(matches!(c.step("package", &up, &a, t0 + 3 * s), Step::Ask(_)), "other words void it");
    // A longer answer that is no yes still voids the question.
    let (c, _) = in_full();
    c.step("package", &up, &a, t0);
    said(&c);
    c.hear_at("what does it upgrade exactly", t0 + s);
    c.utterance_end();
    assert!(!c.asking());
}

/// What stays in full: a not or a no is a no, a question is no answer, and a yes that counted only in full does not run the call once
/// the mode left full (asked again with the strong word of that mode).
#[test]
fn in_full_a_not_is_a_no_a_question_no_answer_and_a_switch_counts_at_once() {
    let reboot = json!({"action": "reboot", "minutes": 0});
    let a = assessment("reboot now", true);
    let t0 = Instant::now();
    let (c, _) = in_full();
    let Step::Ask(v) = c.step("system_power", &reboot, &a, t0) else { panic!() };
    assert_eq!(v["say"], "I want to do this: reboot now. This cannot be undone; unsaved work may be lost. Say yes to go ahead, or no.");
    said(&c);
    assert_eq!(c.hear_at("Should we reboot?", t0), None, "a question is not a yes");
    assert_eq!(c.hear_at(" not now", t0), Some(Answer::No));
    assert!(matches!(c.step("system_power", &reboot, &a, t0), Step::Refused(_)));
    // The switch out of full between his yes and the repeated call.
    let (c, flag) = in_full();
    c.step("system_power", &reboot, &a, t0);
    said(&c);
    assert_eq!(c.hear_at("do it", t0), Some(Answer::Yes));
    flag.store(false, std::sync::atomic::Ordering::SeqCst);
    let Step::Ask(v) = c.step("system_power", &reboot, &a, t0 + Duration::from_secs(1)) else { panic!("asked again outside full") };
    assert!(v["say"].as_str().unwrap().ends_with("Say confirm to go ahead, or no."), "{v}");
    assert_eq!(c.hear_at("yes", t0 + Duration::from_secs(2)), None, "outside full a plain yes does not confirm a reboot");
    assert_eq!(c.hear_at(" confirm", t0 + Duration::from_secs(2)), Some(Answer::Yes));
    assert_eq!(c.step("system_power", &reboot, &a, t0 + Duration::from_secs(3)), Step::Run);
    // The switch back into full before he answers: his plain yes counts at once.
    let c = VoiceConfirm::default();
    c.step("system_power", &reboot, &a, t0);
    assert_eq!(c.hear_at("yes", t0), None, "outside full");
}

/// network-guard.md section 13.4 in full: KAgent's read-back, "Say yes", a plain yes in his first utterance after the question; the
/// words of the utterance going on when it was asked still count for nothing (the armed rule).
#[test]
fn in_full_a_guard_change_takes_a_plain_yes_after_the_question_only() {
    let args = json!({"address": "203.0.113.9", "minutes": 60});
    let t0 = Instant::now();
    let (c, _) = in_full();
    let Step::Ask(v) = c.step("router_block_ip", &args, &guard(BLOCK), t0) else { panic!() };
    assert_eq!(v["say"], "I want to do this: block 203.0.113.9 at the router for 1 hour. Say yes to go ahead, or no.");
    assert_eq!(c.hear_at("yes", t0), None, "words of the utterance going on when it was asked");
    said(&c);
    assert_eq!(c.hear_at("sure, block it", t0 + Duration::from_secs(2)), Some(Answer::Yes));
    assert_eq!(c.step("router_block_ip", &args, &guard(BLOCK), t0 + Duration::from_secs(3)), Step::Run);
}

/// The question is said: its audio, the end of the model's turn, and the page's report that it played all it got.
pub(super) fn said(c: &VoiceConfirm) {
    c.audio();
    c.utterance_end();
    c.played_all();
}

/// The review of 2026-12-17 (fault 1): in full, words before the question count for nothing: the request itself ("update the system,
/// do it") as a late transcript, words while the question is being said, and words within a second of its turn's end before the page
/// reported that it played it all. A quick real yes after the end of playback still counts at once, the first time.
#[test]
fn in_full_words_before_the_question_count_for_nothing() {
    let up = json!({"action": "upgrade"});
    let a = root("upgrade 185 packages (apt)");
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    let (c, _) = in_full();
    assert!(matches!(c.step("package", &up, &a, t0), Step::Ask(_)));
    assert_eq!(c.hear_at("update the system, do it", t0), None, "his request, as a late transcript");
    c.audio();
    assert_eq!(c.hear_at(" do it", t0 + ms(500)), None, "while the question is being said");
    c.utterance_end_at(t0 + ms(2000));
    assert_eq!(c.hear_at("yes", t0 + ms(2200)), None, "right after the turn's end, before the page played it all");
    c.played_all();
    assert_eq!(c.hear_at("yes", t0 + ms(2300)), Some(Answer::Yes), "a quick real yes after the end of playback");
    assert_eq!(c.step("package", &up, &a, t0 + ms(2600)), Step::Run);
    // No report from the page: a yes a second after the turn's end counts.
    let (c, _) = in_full();
    c.step("package", &up, &a, t0);
    c.audio();
    c.utterance_end_at(t0 + ms(1000));
    assert_eq!(c.hear_at("yes", t0 + ms(2100)), Some(Answer::Yes));
    // A turn that ended before the question's audio (the turn of the call) does not make it said.
    let (c, _) = in_full();
    c.step("package", &up, &a, t0);
    c.utterance_end_at(t0);
    c.played_all();
    assert_eq!(c.hear_at("yes", t0 + ms(3000)), None, "not said yet");
    said(&c);
    assert_eq!(c.hear_at("yes", t0 + ms(3000)), Some(Answer::Yes));
}

/// SHOULD 11: the 30 s of a root action's yes count from the END of the question, and the card it answers is told so.
#[test]
fn in_full_the_thirty_seconds_count_from_the_end_of_the_question() {
    let up = json!({"action": "upgrade"});
    let a = root("upgrade 185 packages (apt)");
    let t0 = Instant::now();
    let s = Duration::from_secs(1);
    let (c, _) = in_full();
    c.step("package", &up, &a, t0);
    c.audio();
    c.utterance_end_at(t0 + 10 * s);
    c.played_all();
    assert_eq!(c.hear_at("yes", t0 + 35 * s), Some(Answer::Yes), "25 s after the question ended");
    assert_eq!(c.step("package", &up, &a, t0 + 36 * s), Step::Run);
    assert_eq!(c.yes_window_from(), Some(t0 + 10 * s));
    let (c, _) = in_full();
    c.step("package", &up, &a, t0);
    c.audio();
    c.utterance_end_at(t0 + 10 * s);
    c.played_all();
    assert_eq!(c.hear_at("yes", t0 + 41 * s), None, "31 s after it ended");
}
