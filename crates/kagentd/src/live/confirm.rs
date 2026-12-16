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
    /// A change of the network guard (network-guard.md section 13.4): only an utterance the owner starts after the question answers
    /// it, so words heard before `armed` (the request itself, a late transcript of it) count for nothing.
    guard: bool,
    armed: bool,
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

/// `void_reason` for a change of the network guard.
pub fn void_reason_guard(why: Void) -> &'static str {
    match why {
        Void::WeakYes => "A yes does not count for this one: only the word confirm does.",
        Void::OtherWords => void_reason(why),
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

/// The sentence for a card only a click answers that is no root action (a change of the network guard from a Brain turn,
/// network-guard.md section 13.7).
pub fn sentence_click(summary: &str) -> String {
    format!("I want to do this: {}. Confirm it on the screen: a spoken yes does not count for this one.", summary.trim().trim_end_matches('.'))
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
        let strong = a.privileged || a.destructive || a.guard_action;
        let mut say = say.map_or_else(|| sentence(&a.summary, strong, a.destructive), str::to_string);
        if let Some((_, why)) = self.voided.lock().unwrap().take().filter(|(k, _)| *k == key) {
            say = format!("{} {say}", if a.guard_action { void_reason_guard(why) } else { void_reason(why) });
        }
        // A guard change is held to the root action's rules: 30 s, the first utterance, void after other words (S-27).
        let root = a.root_action || a.guard_action;
        *pending = Some(Pending { key, summary: a.summary.clone(), strong, root, asked_at: now, heard: String::new(), answer: None, closed: false, guard: a.guard_action, armed: false });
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
        // A guard question: the words of the utterance in progress when it was asked are not his answer.
        if p.guard && !p.armed {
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
        // The utterance that was going on when a guard question came is over: from now on his words answer it.
        if let Some(p) = pending.as_mut().filter(|p| p.guard && !p.armed) {
            p.armed = true;
            return;
        }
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

    /// A question about exactly this call (its key) is open and in time, answered or not: its repeated call is no new request.
    pub fn asked(&self, key: &str, now: Instant) -> bool {
        self.pending.lock().unwrap().as_ref().is_some_and(|p| p.key == key && now.duration_since(p.asked_at) <= if p.root { kagent_core::permission::ROOT_VOICE_WINDOW } else { VALID_FOR })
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
#[path = "confirm_tests.rs"]
mod tests;
