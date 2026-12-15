//! Message discipline between the orchestrator and the worker of a task (workflows.md sections 25.1 to 25.4, OH-1): a message that
//! says nothing new is refused, and the talk on one task is capped at `ROUND_TRIPS` round trips without a change. No model is asked:
//! a word list, the last messages of the pair and a counter kept on the task.

use serde::{Deserialize, Serialize};

use super::engine::{Engine, EngineError};
use super::model::{Message, Run, StepStatus, Task};

/// Round trips on one task without a change of state (the owner's decision: 2).
pub const ROUND_TRIPS: u32 = 2;
/// How many messages of the pair a new one is compared with.
pub const RECENT: usize = 5;
/// The longest text the orchestrator sends in one message.
pub const MAX_MESSAGE_CHARS: usize = 4000;

/// Words that only acknowledge. "no", "do it" and "fine" are decisions and are not here.
const ACK_WORDS: [&str; 20] = ["ok", "okay", "k", "thanks", "thank", "thx", "ty", "you", "noted", "understood", "great", "perfect", "cool", "roger", "ack", "acknowledged", "received", "alright", "cheers", "np"];
/// Two-word acknowledgements, taken out as a pair: "it" or "do" alone is not one.
const ACK_PAIRS: [(&str, &str); 4] = [("got", "it"), ("will", "do"), ("sounds", "good"), ("no", "problem")];
/// Words a repeat may add or drop: politeness and acknowledgement, never meaning.
const FILLER: [&str; 12] = ["ok", "okay", "thanks", "thank", "you", "please", "great", "perfect", "cool", "alright", "cheers", "again"];

/// Who wrote a message of the pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Worker,
    Orchestrator,
}

/// The counter of one task: the segments (runs of messages in one direction) since the task's state was `basis`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Talk {
    #[serde(default)]
    pub basis: String,
    #[serde(default)]
    pub segments: u32,
    #[serde(default)]
    pub last: Option<Side>,
}

impl Talk {
    pub fn is_empty(&self) -> bool {
        self.segments == 0 && self.last.is_none() && self.basis.is_empty()
    }
}

/// What a change of the task is measured by: its state, its round and its completed progress steps.
pub fn basis(task: &Task) -> String {
    let done = task.progress.iter().filter(|s| s.status == StepStatus::Completed).count();
    format!("{:?}:{}:{done}", task.state, task.round)
}

/// The segments after a message of `side`, counted from the task's present state (a changed state starts again at 0).
pub fn segments_after(task: &Task, side: Side) -> u32 {
    let (segments, last) = if task.talk.basis == basis(task) { (task.talk.segments, task.talk.last) } else { (0, None) };
    if last == Some(side) { segments } else { segments + 1 }
}

/// Count a message of `side` on the task.
pub fn bump(task: &mut Task, side: Side) {
    let segments = segments_after(task, side);
    task.talk = Talk { basis: basis(task), segments, last: Some(side) };
}

/// The owner spoke on the task (an answer, a comment): the count starts again.
pub fn reset(task: &mut Task) {
    task.talk = Talk::default();
}

/// The words of a text, lower case, letters and digits only.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// A text made of acknowledgement words alone (or of no words at all: an emoji, dots). "no", "do it", "fine, do it" are decisions.
pub fn is_ack(text: &str) -> bool {
    let w = words(text);
    let mut i = 0;
    while i < w.len() {
        if ACK_PAIRS.iter().any(|(a, b)| *a == w[i] && w.get(i + 1).is_some_and(|n| n == b)) {
            i += 2;
        } else if ACK_WORDS.contains(&w[i].as_str()) {
            i += 1;
        } else {
            return false;
        }
    }
    true
}

/// The same word sequence, in order, as one of `recent` once politeness and acknowledgement words are taken out. A correction (another
/// order, a number, a "not") always differs, so it is never a repeat.
pub fn repeats(text: &str, recent: &[&str]) -> bool {
    let plain = |t: &str| words(t).into_iter().filter(|w| !FILLER.contains(&w.as_str())).collect::<Vec<_>>();
    let mine = plain(text);
    !mine.is_empty() && recent.iter().any(|other| plain(other) == mine)
}

/// The last `RECENT` texts of the pair of `task`: the mailbox messages to it and its worker's questions, in time order.
pub fn recent(run: &Run, task: &str) -> Vec<String> {
    let mut all: Vec<(chrono::DateTime<chrono::Utc>, String)> = run.messages.iter().filter(|m| m.task == task).map(|m| (m.at, m.text.clone())).collect();
    all.extend(run.questions.iter().filter(|q| q.task == task).map(|q| (q.asked_at, q.text.clone())));
    all.sort_by_key(|(at, _)| *at);
    all.into_iter().rev().take(RECENT).map(|(_, t)| t).collect()
}

/// Why a message that adds nothing is not sent, or `None` (section 25.2).
pub fn says_nothing(run: &Run, task: &str, text: &str) -> Option<String> {
    if is_ack(text) {
        return Some("not sent: an acknowledgement carries nothing the other side would act on; send a message only when it changes what the recipient does".into());
    }
    let recent = recent(run, task);
    if repeats(text, &recent.iter().map(String::as_str).collect::<Vec<_>>()) {
        return Some(format!("not sent: this repeats a message already delivered on task {task}"));
    }
    None
}

/// The refusal of the orchestrator's message that would start a third round trip (section 25.3).
pub fn capped(task: &str) -> String {
    format!("not sent: {ROUND_TRIPS} round trips on task {task} without a change: decide yourself (workflow_answer with your decision, or no message) or ask the owner (workflow_answer with ask_owner: true)")
}

impl Engine {
    /// `workflow_message` (section 25.4): a message of the orchestrator to the worker of `task`, after the checks of 25.2 and 25.3.
    /// With `owner` (the owner's exact words, `Engine::owner_text`) the text may be empty and is not checked for news: the owner's words are.
    pub fn orchestrator_message(&self, run_id: &str, task: &str, text: &str, owner: Option<String>) -> Result<Message, EngineError> {
        let text = text.trim();
        if (text.is_empty() && owner.is_none()) || text.chars().count() > MAX_MESSAGE_CHARS {
            return Err(EngineError::Invalid(format!("text: 1 to {MAX_MESSAGE_CHARS} characters")));
        }
        let run = self.get(run_id).ok_or_else(|| EngineError::NotFound(format!("no run '{run_id}'")))?;
        let t = run.task(task).ok_or_else(|| EngineError::NotFound(format!("no task '{task}' in this run")))?;
        if super::mailbox::forged(text) || super::relay::holds_marker(text) {
            return Err(EngineError::Invalid("the text starts like a message of the owner or of another worker; the engine adds the prefix itself".into()));
        }
        if let Some(why) = says_nothing(&run, task, text).filter(|_| owner.is_none()) {
            return Err(EngineError::Conflict(why));
        }
        if segments_after(t, Side::Orchestrator) > 2 * ROUND_TRIPS {
            return Err(EngineError::Conflict(capped(task)));
        }
        let m = self.post_relay(run_id, task, None, text, owner)?;
        self.modify(run_id, |r| {
            if let Some(t) = r.task_mut(task) {
                bump(t, Side::Orchestrator);
            }
        })?;
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::TaskState;

    #[test]
    fn acknowledgements_are_known_by_their_words_only() {
        for t in ["ok", "OK!", "Thanks.", "thank you", "Got it, thanks", "noted", "sounds good", "👍", "...", "  ", "no problem", "will do"] {
            assert!(is_ack(t), "{t}");
        }
        for t in ["ok, use sqlite", "yes", "port 8080", "thanks, but the test fails on line 3", "I'll do it", "no", "do it", "fine, do it", "not yet", "it"] {
            assert!(!is_ack(t), "{t}");
        }
    }

    #[test]
    fn a_repeat_is_the_same_words_in_order_and_a_correction_never_is() {
        let recent = ["Use the v2 API for the client and keep the old one", "which port?", "use postgres not sqlite for the store", "Run the server on port 8080 with the debug log and the test config"];
        assert!(repeats("use the V2 api for the client, and keep the old one!", &recent));
        assert!(repeats("Which port, please", &recent), "politeness is not news");
        assert!(repeats("Ok, thanks: use the v2 API for the client and keep the old one", &recent));
        // Corrections: another order, a number, a negation.
        assert!(!repeats("use sqlite not postgres for the store", &recent), "the order is the meaning");
        assert!(!repeats("Run the server on port 8081 with the debug log and the test config", &recent), "another number");
        assert!(!repeats("Use the v2 API for the client and do not keep the old one", &recent), "a negation");
        assert!(!repeats("use the v2 API for the client and keep the old one please not", &recent));
        assert!(!repeats("use the v1 API", &recent) && !repeats("which host?", &recent) && !repeats("anything", &[]));
        assert!(!repeats("please", &["thanks"]), "no words left is not a repeat (an acknowledgement is refused as one)");
    }

    #[test]
    fn segments_count_directions_and_a_state_change_starts_again() {
        let mut t = Task::new("T1", "t");
        assert_eq!(segments_after(&t, Side::Worker), 1);
        bump(&mut t, Side::Worker);
        bump(&mut t, Side::Worker);
        assert_eq!(t.talk.segments, 1, "two messages in a row are one segment");
        bump(&mut t, Side::Orchestrator);
        bump(&mut t, Side::Worker);
        bump(&mut t, Side::Orchestrator);
        assert_eq!((t.talk.segments, segments_after(&t, Side::Worker), segments_after(&t, Side::Orchestrator)), (4, 5, 4));
        t.round += 1;
        assert_eq!(segments_after(&t, Side::Worker), 1, "a new round is a change");
        t.round -= 1;
        t.state = TaskState::InReview;
        assert_eq!(segments_after(&t, Side::Worker), 1, "a new state is a change");
        t.state = TaskState::Waiting;
        t.progress.push(crate::workflow::model::ProgressStep { title: "a".into(), status: StepStatus::Completed });
        assert_eq!(segments_after(&t, Side::Worker), 1, "a completed step is a change");
        reset(&mut t);
        assert!(t.talk.is_empty());
    }
}
