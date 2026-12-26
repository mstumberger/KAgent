//! Tests of the spoken confirmation of root actions, moved from confirm_tests.rs.

use super::*;

pub(super) fn root(summary: &str) -> CallAssessment {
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
