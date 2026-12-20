//! The spoken confirmation of the live model's calls (voice.md section 12, priv-ops.md section 8, network-guard.md section 13.4).

use super::*;
use kagent_core::tool::{CallAssessment, ToolContract};

/// vision.md section 3: the first look of a voice session is asked out loud, the yes covers the later ones.
#[test]
fn a_look_is_asked_once_per_voice_session() {
    let c = VoiceConfirm::default();
    let a = assessment("screenshot of the window", false);
    let args = json!({"target": "window"});
    let say = "I want to look at your active window. Say yes to go ahead, or no.";
    let t0 = Instant::now();
    assert!(!c.covers("screen"));
    let Step::Ask(v) = c.step_once("screen", &args, &a, say, t0) else { panic!("the first look is asked") };
    assert_eq!((v["status"].as_str(), v["say"].as_str()), (Some("needs_confirmation"), Some(say)), "the sentence of the spec, word for word");
    assert_eq!(c.step_once("screen", &args, &a, say, t0), c.step_once("screen", &args, &a, say, t0), "asked again until the owner answers");
    assert!(!c.covers("screen"), "nothing is covered before a yes");
    assert_eq!(c.hear("yes"), Some(Answer::Yes));
    assert_eq!(c.step_once("screen", &args, &a, say, t0), Step::Run, "the yes runs the call");
    assert!(c.covers("screen"));
    // Later looks, also of another target, run without a question.
    assert_eq!(c.step_once("screen", &json!({"target": "monitor"}), &a, "x", t0), Step::Run);
    assert_eq!(c.step_once("screen", &args, &a, say, t0 + VALID_FOR * 10), Step::Run, "however long after");
    // Another tool is not covered by it.
    assert!(!c.covers("terminal"));
    // A new voice session (a new VoiceConfirm) asks again; a no is not remembered.
    let fresh = VoiceConfirm::default();
    assert!(matches!(fresh.step_once("screen", &args, &a, say, t0), Step::Ask(_)));
    assert_eq!(fresh.hear("no"), Some(Answer::No));
    assert!(matches!(fresh.step_once("screen", &args, &a, say, t0), Step::Refused(_)));
    assert!(!fresh.covers("screen"), "a no covers nothing");
    assert!(matches!(fresh.step_once("screen", &args, &a, say, t0), Step::Ask(_)), "and the next look is asked again");
}

fn assessment(summary: &str, destructive: bool) -> CallAssessment {
    let contract = ToolContract::read_only("system_power", "", json!({"type": "object"}));
    let mut a = CallAssessment::from_contract(&contract, summary.into(), summary.into());
    a.read_only = false;
    if destructive {
        a = a.destructive();
    }
    a
}

fn status(step: &Step) -> &str {
    match step {
        Step::Ask(v) | Step::Refused(v) => v["status"].as_str().unwrap(),
        Step::Run => "run",
    }
}

/// The session of 2026-11-27: "How can we fix it?", and the live model rebooted the PC.
#[test]
fn a_reboot_is_asked_out_loud_and_runs_only_after_a_spoken_confirm() {
    let c = VoiceConfirm::default();
    let reboot = json!({"action": "reboot", "minutes": 0});
    let a = assessment("reboot now", true);
    let t0 = Instant::now();
    let first = c.step("system_power", &reboot, &a, t0);
    assert_eq!(status(&first), "needs_confirmation", "the first call never runs");
    let Step::Ask(v) = &first else { unreachable!() };
    assert_eq!(v["say"], "I want to do this: reboot now. This cannot be undone; unsaved work may be lost. Say confirm to go ahead, or no.");
    assert_eq!(c.waiting().as_deref(), Some("reboot now"));
    // The model calls again before the owner answered: still not run.
    assert_eq!(status(&c.step("system_power", &reboot, &a, t0)), "needs_confirmation");
    // Words that are not a strong confirmation do not count.
    assert_eq!(c.hear("How can we fix it?"), None);
    assert_eq!(c.hear(" yes"), None, "a bare yes is not enough for a reboot");
    assert_eq!(c.hear(" confirm"), Some(Answer::Yes));
    assert_eq!(c.waiting(), None);
    // Other arguments are another call: asked anew.
    assert_eq!(status(&c.step("system_power", &json!({"action": "poweroff"}), &a, t0)), "needs_confirmation");
}

#[test]
fn the_confirmed_call_runs_once_and_a_no_refuses_it() {
    let c = VoiceConfirm::default();
    let args = json!({"action": "reboot"});
    let a = assessment("reboot now", true);
    let t0 = Instant::now();
    c.step("system_power", &args, &a, t0);
    c.hear("yes, reboot");
    assert_eq!(c.step("system_power", &args, &a, t0), Step::Run);
    assert_eq!(status(&c.step("system_power", &args, &a, t0)), "needs_confirmation", "one confirmation runs one call");
    c.hear("no, don't");
    assert_eq!(status(&c.step("system_power", &args, &a, t0)), "denied");
}

/// The session of 2026-11-27, 22:03: the live model sent the same `terminal send`
/// 25 times in 15 seconds, into the owner's only terminal.
#[test]
fn the_same_changing_call_runs_once_in_the_window() {
    let r = Repeats::default();
    let args = json!({"action": "send", "target": "konsole", "text": "systemctl --failed"});
    let t0 = Instant::now();
    assert!(r.first("terminal", &args, t0));
    for i in 1..25 {
        assert!(!r.first("terminal", &args, t0 + Duration::from_millis(600 * i)), "repeat {i} is refused");
    }
    assert!(r.first("terminal", &json!({"action": "send", "target": "konsole", "text": "uptime"}), t0), "another text is another call");
    assert!(r.first("terminal", &args, t0 + REPEAT_WINDOW + Duration::from_secs(1)), "later it may run again");
}

fn root(summary: &str) -> CallAssessment {
    let mut a = assessment(summary, false);
    a.privileged = true;
    a.root_action = true;
    a
}

/// priv-ops.md section 8: a spoken yes confirms only the root action just read out, only in time, and not after
/// something else was said in between.
#[test]
fn a_root_action_is_confirmed_only_right_after_its_question() {
    let up = json!({"action": "upgrade"});
    let shell = json!({"command": "apt-get clean", "sudo": true});
    let t0 = Instant::now();
    let c = VoiceConfirm::default();
    let Step::Ask(v) = c.step("package", &up, &root("upgrade 12 packages, 3 of them security updates (apt)"), t0) else { panic!() };
    assert_eq!(v["say"], "I want to do this: upgrade 12 packages, 3 of them security updates (apt). Say confirm to go ahead, or no.");
    // A second, different root action is read out: the yes is for it, not for the first.
    c.step("shell", &shell, &root("as ROOT: apt-get clean"), t0);
    assert_eq!(c.hear_at("confirm", t0), Some(Answer::Yes));
    assert!(matches!(c.step("package", &up, &root("upgrade 12 packages"), t0), Step::Ask(_)), "the first is asked again, not run");
    // Too late.
    let c = VoiceConfirm::default();
    c.step("package", &up, &root("upgrade 12 packages"), t0);
    assert_eq!(c.hear_at("confirm", t0 + Duration::from_secs(31)), None);
    assert!(matches!(c.step("package", &up, &root("upgrade 12 packages"), t0 + Duration::from_secs(31)), Step::Ask(_)));
    // Another utterance in between voids the question.
    let c = VoiceConfirm::default();
    c.step("package", &up, &root("upgrade 12 packages"), t0);
    c.utterance_end();
    assert!(c.waiting().is_some(), "the model's own turn (nothing heard) does not void it");
    assert_eq!(c.hear_at("what is the weather", t0), None);
    c.utterance_end();
    assert_eq!(c.hear_at("confirm", t0), None, "the question is void");
    assert!(matches!(c.step("package", &up, &root("upgrade 12 packages"), t0), Step::Ask(_)));
    // In the first utterance, in time: runs. A bare yes, and a yes with the action's word, are not enough.
    assert_eq!(c.hear_at("yes", t0 + Duration::from_secs(5)), None);
    assert_eq!(c.hear_at(" upgrade", t0 + Duration::from_secs(5)), None, "yes upgrade is not a root confirmation");
    assert_eq!(c.hear_at(" confirm", t0 + Duration::from_secs(6)), Some(Answer::Yes));
    assert_eq!(c.step("package", &up, &root("upgrade 12 packages"), t0), Step::Run);
    // A plain action keeps today's rules: an utterance in between does not void it.
    let c = VoiceConfirm::default();
    c.step("message", &json!({"text": "hi"}), &assessment("send a message", false), t0);
    c.hear_at("hmm", t0);
    c.utterance_end();
    assert_eq!(c.hear_at(" yes", t0), Some(Answer::Yes));
}

/// Security review F2: a yes is void after later speech, and the repeated call comes within 30 s.
#[test]
fn a_root_yes_is_void_after_later_speech_and_after_30_seconds() {
    let up = json!({"action": "upgrade"});
    let t0 = Instant::now();
    let c = VoiceConfirm::default();
    c.step("package", &up, &root("upgrade 2 packages"), t0);
    assert_eq!(c.hear_at("confirm", t0), Some(Answer::Yes));
    c.utterance_end();
    c.hear_at("actually wait, what was that", t0 + Duration::from_secs(2));
    assert!(matches!(c.step("package", &up, &root("upgrade 2 packages"), t0 + Duration::from_secs(3)), Step::Ask(_)), "the later words void the yes");
    // The yes is kept while the same utterance goes on, and the repeated call runs.
    let c = VoiceConfirm::default();
    c.step("package", &up, &root("upgrade 2 packages"), t0);
    c.hear_at("confirm", t0);
    c.hear_at(" please", t0);
    assert_eq!(c.step("package", &up, &root("upgrade 2 packages"), t0 + Duration::from_secs(5)), Step::Run);
    // The repeated call after 30 s is asked again (other calls keep 90 s).
    let c = VoiceConfirm::default();
    c.step("package", &up, &root("upgrade 2 packages"), t0);
    c.hear_at("confirm", t0 + Duration::from_secs(1));
    assert!(matches!(c.step("package", &up, &root("upgrade 2 packages"), t0 + Duration::from_secs(31)), Step::Ask(_)));
    let c = VoiceConfirm::default();
    c.step("message", &json!({"t": 1}), &assessment("send a message", false), t0);
    c.hear_at("yes", t0);
    assert_eq!(c.step("message", &json!({"t": 1}), &assessment("send a message", false), t0 + Duration::from_secs(60)), Step::Run);
}

#[test]
fn a_plain_action_takes_a_yes_and_an_old_answer_expires() {
    let c = VoiceConfirm::default();
    let args = json!({"text": "hi"});
    let a = assessment("send a message", false);
    let t0 = Instant::now();
    let Step::Ask(v) = c.step("message", &args, &a, t0) else { panic!() };
    assert_eq!(v["say"], "I want to do this: send a message. Say yes to go ahead, or no.");
    c.hear("yes");
    assert_eq!(status(&c.step("message", &args, &a, t0 + VALID_FOR + Duration::from_secs(1))), "needs_confirmation", "too late: asked again");
}

fn guard(summary: &str) -> CallAssessment {
    let mut a = assessment(summary, false);
    a.always_ask = true;
    a.guard_action = true;
    a
}

const BLOCK: &str = "block 203.0.113.9 at the router for 1 hour";

/// The model asks, says the question, and the turn ends: the owner's next utterance is his answer.
fn asked(c: &VoiceConfirm, args: &Value, t0: Instant) -> Value {
    let Step::Ask(v) = c.step("router_block_ip", args, &guard(BLOCK), t0) else { panic!("asked") };
    said(c);
    v
}

/// network-guard.md section 13.4: KAgent's sentence; only "confirm" in his first utterance after it, then the repeated call, runs it once.
#[test]
fn a_guard_change_runs_once_after_the_owners_own_confirm() {
    let args = json!({"address": "203.0.113.9", "minutes": 60});
    let t0 = Instant::now();
    let c = VoiceConfirm::default();
    let v = asked(&c, &args, t0);
    assert_eq!(v["say"], "I want to do this: block 203.0.113.9 at the router for 1 hour. Say confirm to go ahead, or no.");
    assert_eq!(c.hear_at("confirm", t0 + Duration::from_secs(3)), Some(Answer::Yes));
    assert_eq!(c.step("router_block_ip", &args, &guard(BLOCK), t0 + Duration::from_secs(4)), Step::Run);
    assert!(matches!(c.step("router_block_ip", &args, &guard(BLOCK), t0 + Duration::from_secs(5)), Step::Ask(_)), "one confirm runs one call");
    // The Slovenian word.
    let c = VoiceConfirm::default();
    asked(&c, &args, t0);
    assert_eq!(c.hear_at("potrdi", t0), Some(Answer::Yes));
    assert_eq!(c.step("router_block_ip", &args, &guard(BLOCK), t0), Step::Run);
}

#[test]
fn a_yes_a_not_another_subject_and_words_before_the_question_confirm_nothing() {
    let args = json!({"address": "203.0.113.9"});
    let t0 = Instant::now();
    for said in ["yes", "ok, go ahead", "yes, block it", "please do not block it", "do not confirm", "what is the weather tomorrow", "and how much did the laptop send"] {
        let c = VoiceConfirm::default();
        asked(&c, &args, t0);
        assert_ne!(c.hear_at(said, t0), Some(Answer::Yes), "{said}");
        c.utterance_end();
        assert_eq!(c.hear_at("confirm", t0), None, "{said}: the question went void");
        let Step::Ask(v) = c.step("router_block_ip", &args, &guard(BLOCK), t0) else { panic!("{said}: asked again, not run") };
        assert!(v["say"].as_str().unwrap().ends_with("Say confirm to go ahead, or no."), "{v}");
    }
    // A weak yes says why the question is asked again.
    let c = VoiceConfirm::default();
    asked(&c, &args, t0);
    c.hear_at("yes", t0);
    c.utterance_end();
    let Step::Ask(v) = c.step("router_block_ip", &args, &guard(BLOCK), t0) else { panic!() };
    assert!(v["say"].as_str().unwrap().starts_with("A yes does not count for this one: only the word confirm does. I want to do this: block"), "{v}");
    // "Confirm" said before the question, or as a late transcript of the utterance that was going on when it was asked: nothing.
    let c = VoiceConfirm::default();
    c.hear_at("block 203.0.113.9 for an hour, confirm", t0);
    let Step::Ask(_) = c.step("router_block_ip", &args, &guard(BLOCK), t0) else { panic!() };
    assert_eq!(c.hear_at(" confirm", t0), None, "the utterance in progress when the question came");
    said(&c);
    assert!(c.waiting().is_some(), "still waiting for his answer");
    assert_eq!(c.hear_at("confirm", t0), Some(Answer::Yes), "his next utterance answers");
}

#[test]
fn speech_between_the_question_and_the_repeated_call_voids_it_and_a_second_target_asks_again() {
    let args = json!({"address": "203.0.113.9"});
    let other = json!({"address": "203.0.113.10"});
    let t0 = Instant::now();
    // Confirm, then other words before the model's repeated call: void.
    let c = VoiceConfirm::default();
    asked(&c, &args, t0);
    assert_eq!(c.hear_at("confirm", t0), Some(Answer::Yes));
    c.utterance_end();
    c.hear_at("wait, which one was that", t0);
    let Step::Ask(v) = c.step("router_block_ip", &args, &guard(BLOCK), t0) else { panic!("the later words void the confirm") };
    assert!(v["say"].as_str().unwrap().starts_with("Something else was said after my question, so I ask again."), "{v}");
    // A confirm binds to the target read out: another target is asked, and the first is not run by that confirm.
    let c = VoiceConfirm::default();
    asked(&c, &args, t0);
    assert!(matches!(c.step("router_block_ip", &other, &guard("block 203.0.113.10 at the router for 1 hour"), t0), Step::Ask(_)));
    said(&c);
    assert_eq!(c.hear_at("confirm", t0), Some(Answer::Yes));
    assert!(matches!(c.step("router_block_ip", &args, &guard(BLOCK), t0), Step::Ask(_)), "the first target is asked again");
    // The repeated call after 30 s is asked again.
    let c = VoiceConfirm::default();
    asked(&c, &args, t0);
    c.hear_at("confirm", t0 + Duration::from_secs(2));
    assert!(matches!(c.step("router_block_ip", &args, &guard(BLOCK), t0 + Duration::from_secs(31)), Step::Ask(_)));
    assert!(!c.asked("x", t0));
}

/// network-guard.md section 13.7: pipeline voice reads a click-only guard card with KAgent's own words.
#[test]
fn a_click_only_guard_card_is_read_with_the_screen_sentence() {
    assert_eq!(sentence_click("block 203.0.113.0/24 at the router for 1 hour."), "I want to do this: block 203.0.113.0/24 at the router for 1 hour. Confirm it on the screen: a spoken yes does not count for this one.");
}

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

/// Part 3 (the session of 2026-12-06): the repeated call came before the transcript of his answer. It waits for the late "yes" and
/// runs, instead of asking again; with no answer it is asked again after the wait; with no open question it does not wait.
#[tokio::test]
async fn the_repeated_call_waits_for_a_late_transcript_of_his_answer() {
    let c = Arc::new(VoiceConfirm::default());
    let args = json!({"action": "reboot", "minutes": 0});
    let a = assessment("reboot now", true);
    let k = key("system_power", &args);
    assert!(matches!(c.step("system_power", &args, &a, Instant::now()), Step::Ask(_)));
    let late = c.clone();
    let hearing = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        late.hear("confirm")
    });
    let started = Instant::now();
    c.wait_answer(&k, LATE_ANSWER).await;
    assert!(started.elapsed() < LATE_ANSWER, "it went on when the answer came");
    assert_eq!(c.step("system_power", &args, &a, Instant::now()), Step::Run, "the late confirm runs it, no second question");
    assert_eq!(hearing.await.unwrap(), Some(Answer::Yes));
    // No answer: it waits the time, then the question is asked again.
    c.step("system_power", &args, &a, Instant::now());
    let started = Instant::now();
    c.wait_answer(&k, Duration::from_millis(200)).await;
    assert!(started.elapsed() >= Duration::from_millis(200));
    assert!(matches!(c.step("system_power", &args, &a, Instant::now()), Step::Ask(_)));
    // Another call, or an answered question: no wait.
    let started = Instant::now();
    c.wait_answer(&key("system_power", &json!({"action": "poweroff"})), LATE_ANSWER).await;
    c.hear(" no");
    c.wait_answer(&k, LATE_ANSWER).await;
    assert!(started.elapsed() < Duration::from_millis(100));
}

/// The question is said: its audio, the end of the model's turn, and the page's report that it played all it got.
fn said(c: &VoiceConfirm) {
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
