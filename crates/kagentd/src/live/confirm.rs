//! Spoken confirmation of the live model's actions (voice.md section 12). A call the
//! permission engine would ask about does not run on the model's first call and raises
//! no card: the model gets `needs_confirmation` and a sentence to say ("I want to reboot
//! the computer now. Say confirm to go ahead, or no."). Only the owner's own speech
//! heard after that (the input transcription, never the model's output) answers it. The
//! model then calls the same tool with the same arguments again, and that call runs with
//! its card answered by the voice, so nothing waits for a click.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use kagent_core::tool::CallAssessment;

use super::approve::{classify_for, Answer};

/// How long a spoken answer stays good for the repeated call.
pub const VALID_FOR: Duration = Duration::from_secs(90);

#[derive(Debug, Clone)]
struct Pending {
    key: String,
    summary: String,
    /// Root or destructive: only an explicit "confirm" / "approve" / "potrdi" counts.
    strong: bool,
    /// An update, upgrade or root shell command (priv-ops.md section 8): the answer comes within 30 s, in the first
    /// thing the owner says after the question.
    root: bool,
    asked_at: Instant,
    /// The owner's speech since the question was asked.
    heard: String,
    answer: Option<Answer>,
    /// A root action's yes was heard and that utterance ended: any later words void it.
    closed: bool,
}

/// What the live session does with a call that would need approval.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Not asked yet (or asked about another call): ask now with this tool response.
    Ask(Value),
    /// The owner confirmed this call: run it and answer its card by voice.
    Run,
    /// The owner said no to this call.
    Refused(Value),
}

/// The one question a live session has open at a time.
#[derive(Default)]
pub struct VoiceConfirm {
    pending: Mutex<Option<Pending>>,
    /// Tools the owner said yes to for the rest of the voice session (`screen`, vision.md section 3).
    covered: Mutex<HashSet<String>>,
    /// Root actions started before their question, by call key, and the results of those that ended with nobody waiting.
    pub runs: super::root_runs::RootRuns,
    /// The root question that went void last (its call key) and why, so the next question says it (priv-ops.md section 8).
    voided: Mutex<Option<(String, Void)>>,
}

/// Why a root action's question went void.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Void {
    /// The owner said a yes that does not count for a root action ("yes", "go ahead").
    WeakYes,
    /// The owner said something else after the question, or after his "confirm".
    OtherWords,
}

/// What the question says first when the one before it went void.
pub fn void_reason(why: Void) -> &'static str {
    match why {
        Void::WeakYes => "A yes does not count for a root action: only the word confirm does.",
        Void::OtherWords => "Something else was said after my question, so I ask again.",
    }
}

/// Within this time the same changing call (tool and arguments) is not run twice: a
/// live model that loops on one action is stopped after the first.
pub const REPEAT_WINDOW: Duration = Duration::from_secs(20);

/// The changing calls a live session ran a moment ago.
#[derive(Default)]
pub struct Repeats {
    ran: Mutex<Vec<(String, Instant)>>,
}

impl Repeats {
    /// Record that the call runs now; false when the same call ran within
    /// `REPEAT_WINDOW` (it must not run again).
    pub fn first(&self, tool: &str, args: &Value, now: Instant) -> bool {
        let key = key(tool, args);
        let mut ran = self.ran.lock().unwrap();
        ran.retain(|(_, at)| now.duration_since(*at) <= REPEAT_WINDOW);
        if ran.iter().any(|(k, _)| *k == key) {
            return false;
        }
        ran.push((key, now));
        true
    }
}

/// A call's identity: the tool and its exact arguments.
pub fn key(tool: &str, args: &Value) -> String {
    format!("{tool} {args}")
}

/// The sentence the model says (pure, tested).
pub fn sentence(summary: &str, strong: bool, destructive: bool) -> String {
    let what = summary.trim().trim_end_matches('.');
    let warning = if destructive { " This cannot be undone; unsaved work may be lost." } else { "" };
    let how = if strong { "Say confirm to go ahead, or no." } else { "Say yes to go ahead, or no." };
    format!("I want to do this: {what}.{warning} {how}")
}

/// The sentence for a root action that only a click confirms (outside `full`, or a command that cannot be said).
pub fn sentence_screen(summary: &str) -> String {
    format!("I want to do this as root: {}. Confirm it on the screen: a spoken yes does not count for this one.", summary.trim().trim_end_matches('.'))
}

/// The sentence for the card of an outside agent: it says who asks and needs the strong word (agent-integration.md section 5).
pub fn sentence_agent(summary: &str) -> String {
    format!("{}. This is a request of an outside agent. Say confirm to allow it, or no.", summary.trim().trim_end_matches('.'))
}

impl VoiceConfirm {
    /// The step for a call the engine would ask about, at `now` (the tests' short form of `step_saying`).
    #[cfg(test)]
    pub fn step(&self, tool: &str, args: &Value, a: &CallAssessment, now: Instant) -> Step {
        self.step_saying(tool, args, a, now, None)
    }

    /// The tool was said yes to once in this voice session: its later calls are not asked.
    pub fn covers(&self, tool: &str) -> bool {
        self.covered.lock().unwrap().contains(tool)
    }

    /// A call that is asked once per voice session (vision.md section 3): the first is asked with
    /// `say`, and the owner's yes covers every later call of the tool in this session.
    pub fn step_once(&self, tool: &str, args: &Value, a: &CallAssessment, say: &str, now: Instant) -> Step {
        if self.covers(tool) {
            return Step::Run;
        }
        let step = self.step_saying(tool, args, a, now, Some(say));
        if step == Step::Run {
            self.covered.lock().unwrap().insert(tool.to_string());
        }
        step
    }

    pub fn step_saying(&self, tool: &str, args: &Value, a: &CallAssessment, now: Instant, say: Option<&str>) -> Step {
        let key = key(tool, args);
        let mut pending = self.pending.lock().unwrap();
        // A root action's repeated call comes within 30 s of the question, not the 90 s of other calls.
        let valid = |p: &Pending| if p.root { kagent_core::permission::ROOT_VOICE_WINDOW } else { VALID_FOR };
        if let Some(p) = pending.as_ref().filter(|p| p.key == key && now.duration_since(p.asked_at) <= valid(p)) {
            match p.answer {
                Some(Answer::Yes) => {
                    *pending = None;
                    return Step::Run;
                }
                Some(Answer::No) => {
                    *pending = None;
                    return Step::Refused(json!({"status": "denied", "output": "not executed: the owner said no. Do not try again unless they ask."}));
                }
                None => {
                    let say = say.map_or_else(|| sentence(&a.summary, p.strong, a.destructive), str::to_string);
                    return Step::Ask(json!({"status": "needs_confirmation", "say": say, "output": "not executed yet: the owner has not confirmed. Say the `say` text and wait for their answer."}));
                }
            }
        }
        let strong = a.privileged || a.destructive;
        let mut say = say.map_or_else(|| sentence(&a.summary, strong, a.destructive), str::to_string);
        if let Some((_, why)) = self.voided.lock().unwrap().take().filter(|(k, _)| *k == key) {
            say = format!("{} {say}", void_reason(why));
        }
        *pending = Some(Pending { key, summary: a.summary.clone(), strong, root: a.root_action, asked_at: now, heard: String::new(), answer: None, closed: false });
        Step::Ask(json!({
            "status": "needs_confirmation",
            "say": say,
            "output": "not executed: actions that change the system need the owner's spoken confirmation. Say the `say` text word for word and wait. If they confirm, call this tool again with exactly the same arguments; if they say no, drop it."
        }))
    }

    /// The owner's latest words. Answers the open question once; returns the answer then.
    pub fn hear(&self, chunk: &str) -> Option<Answer> {
        self.hear_at(chunk, Instant::now())
    }

    /// `hear` at `now`. A root action's question takes no yes after `ROOT_VOICE_WINDOW`: it is void then.
    pub fn hear_at(&self, chunk: &str, now: Instant) -> Option<Answer> {
        let mut pending = self.pending.lock().unwrap();
        // A root action's yes is void once the owner says anything in a later utterance before the repeated call.
        if pending.as_ref().is_some_and(|p| p.root && p.closed && !super::approve::words(chunk).is_empty()) {
            let p = pending.take().unwrap();
            *self.voided.lock().unwrap() = Some((p.key, Void::OtherWords));
            return None;
        }
        let p = pending.as_mut().filter(|p| p.answer.is_none())?;
        if p.root && now.duration_since(p.asked_at) > kagent_core::permission::ROOT_VOICE_WINDOW {
            *pending = None;
            return None;
        }
        p.heard.push_str(chunk);
        // Only "confirm" or "approve" answer a root action: never "yes" with the action's word.
        let action = if p.root { "" } else { p.summary.as_str() };
        let answer = classify_for(&p.heard, p.strong, action)?;
        p.answer = Some(answer);
        Some(answer)
    }

    /// The owner finished an utterance (the live model's turn ended). A root action's question that it did not answer is
    /// void: something else was said in between, so a later "confirm" confirms nothing and the next call asks again.
    pub fn utterance_end(&self) {
        let mut pending = self.pending.lock().unwrap();
        if pending.as_ref().is_some_and(|p| p.root && p.answer.is_none() && !p.heard.trim().is_empty()) {
            let p = pending.take().unwrap();
            let weak = classify_for(&p.heard, false, "") == Some(Answer::Yes);
            *self.voided.lock().unwrap() = Some((p.key, if weak { Void::WeakYes } else { Void::OtherWords }));
        } else if let Some(p) = pending.as_mut().filter(|p| p.root && p.answer.is_some()) {
            p.closed = true;
        }
    }

    /// The question about `key` is answered by the end of its run (priv-ops.md section 8): it waits no more.
    pub fn forget_question(&self, key: &str) {
        let mut pending = self.pending.lock().unwrap();
        if pending.as_ref().is_some_and(|p| p.key == key) {
            *pending = None;
        }
    }

    /// A question waits for the owner's answer (an outcome is held back meanwhile, factory.md section 6.4).
    pub fn asking(&self) -> bool {
        self.pending.lock().unwrap().as_ref().is_some_and(|p| p.answer.is_none())
    }

    /// The summary of the open question, while it waits for an answer.
    #[cfg(test)]
    pub fn waiting(&self) -> Option<String> {
        self.pending.lock().unwrap().as_ref().filter(|p| p.answer.is_none()).map(|p| p.summary.clone())
    }
}

#[cfg(test)]
mod tests {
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
}
