//! The runs of root actions whose card goes up before the spoken question (priv-ops.md section 8): held by call key
//! until the model's repeated call takes the result, or, when the run ends with nobody waiting (the owner clicked the
//! card, or the question went void), released with its result, which the repeated call of the same call then gets
//! instead of a new question and a new run.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

/// The run of a root action whose card is already on the screen while its question is asked: the call and the run.
pub type RootRun = (kagent_core::protocol::ToolCall, tokio::task::JoinHandle<(kagent_core::protocol::Message, kagent_core::protocol::ToolCallStatus)>);

/// How long the result of a released run answers its repeated call (the 90 s of a spoken answer).
pub const ENDED_FOR: Duration = super::confirm::VALID_FOR;

#[derive(Default)]
pub struct RootRuns {
    held: Mutex<HashMap<String, RootRun>>,
    /// Released runs: the call key, when, and the tool response for its repeated call.
    ended: Mutex<Vec<(String, Instant, Value)>>,
}

impl RootRuns {
    /// A run for `key` is held and still going.
    pub fn has(&self, key: &str) -> bool {
        let mut runs = self.held.lock().unwrap();
        runs.retain(|_, (_, h)| !h.is_finished());
        runs.contains_key(key)
    }

    pub fn hold(&self, key: String, run: RootRun) {
        self.held.lock().unwrap().insert(key, run);
    }

    /// The repeated call takes the run and answers the model with its result.
    pub fn take(&self, key: &str) -> Option<RootRun> {
        self.held.lock().unwrap().remove(key)
    }

    /// Take the held runs of `tool` that `stale(key, call_id)` names: the caller denies their waiting cards, so a new
    /// question never stands beside an older card that a spoken yes can no longer answer.
    pub fn take_where(&self, tool: &str, stale: impl Fn(&str, &str) -> bool) -> Vec<RootRun> {
        let prefix = format!("{tool} ");
        let mut held = self.held.lock().unwrap();
        let keys: Vec<String> = held.iter().filter(|(k, (call, _))| k.starts_with(&prefix) && stale(k, &call.id)).map(|(k, _)| k.clone()).collect();
        keys.iter().filter_map(|k| held.remove(k)).collect()
    }

    /// The run of `call_id` ended. True when nobody took it: it is no longer held, and the repeated call of `key` gets
    /// `response` (once, within `ENDED_FOR`). False when a repeated call took it: that call answers the model.
    pub fn release(&self, key: &str, call_id: &str, response: Value, now: Instant) -> bool {
        let mut held = self.held.lock().unwrap();
        if !held.get(key).is_some_and(|(call, _)| call.id == call_id) {
            return false;
        }
        held.remove(key);
        let mut ended = self.ended.lock().unwrap();
        ended.retain(|(k, at, _)| k != key && now.duration_since(*at) <= ENDED_FOR);
        ended.push((key.to_string(), now, response));
        true
    }

    /// The result of a released run of this call, for its repeated call: once, and only within `ENDED_FOR`.
    pub fn ended(&self, key: &str, now: Instant) -> Option<Value> {
        let mut ended = self.ended.lock().unwrap();
        ended.retain(|(_, at, _)| now.duration_since(*at) <= ENDED_FOR);
        let i = ended.iter().position(|(k, _, _)| k == key)?;
        Some(ended.remove(i).2)
    }
}

/// The text turn for the live model when a held run ended with nobody waiting: KAgent's own words only (the summary and
/// the status), never the package manager's output.
pub fn ended_note(summary: &str, status: &str) -> String {
    let how = match status {
        "ok" => "it finished",
        "denied" => "it was denied and did not run",
        _ => "it failed",
    };
    format!("[KAgent: the root action you asked about ended: {}: {how}. Its result is in the chat. Tell the owner in one sentence; do not call it again and do not ask him to confirm it again.]", summary.trim().trim_end_matches('.'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live::confirm::{key, Step, VoiceConfirm};
    use kagent_core::protocol::{Message, ToolCall, ToolCallStatus};
    use kagent_core::tool::{CallAssessment, ToolContract};
    use serde_json::json;

    fn root(summary: &str) -> CallAssessment {
        let contract = ToolContract::read_only("package", "", json!({"type": "object"}));
        let mut a = CallAssessment::from_contract(&contract, summary.into(), summary.into());
        a.read_only = false;
        a.privileged = true;
        a.root_action = true;
        a
    }

    fn run(id: &str) -> RootRun {
        let call = ToolCall { id: id.into(), name: "package".into(), input: json!({"action": "upgrade"}) };
        (call, tokio::spawn(async { (Message::user("r"), ToolCallStatus::Error) }))
    }

    /// The session of 2026-12-06: the owner clicked Allow on the upgrade's card, the run ended with nobody waiting,
    /// and the model's repeated call got a new question instead of the result.
    #[tokio::test]
    async fn a_run_answered_by_a_click_answers_the_repeated_call() {
        let c = VoiceConfirm::default();
        let up = json!({"action": "upgrade"});
        let k = key("package", &up);
        let t0 = Instant::now();
        assert!(matches!(c.step("package", &up, &root("upgrade the system's packages (apt)"), t0), Step::Ask(_)));
        c.runs.hold(k.clone(), run("c1"));
        // Something else was said: the question is void; the owner clicks the card; the run ends.
        c.hear_at("allora", t0);
        c.utterance_end();
        assert!(!c.runs.release(&k, "c0", json!({"status": "error"}), t0), "another call's run is not this one");
        assert!(c.runs.release(&k, "c1", json!({"status": "error", "output": "refused"}), t0));
        assert_eq!(c.runs.ended(&k, t0 + Duration::from_secs(5)), Some(json!({"status": "error", "output": "refused"})), "the repeated call gets the result");
        assert_eq!(c.runs.ended(&k, t0 + Duration::from_secs(6)), None, "once");
        // A run that the repeated call took is not released: that call answers the model.
        c.runs.hold(k.clone(), run("c2"));
        assert!(c.runs.take(&k).is_some());
        assert!(!c.runs.release(&k, "c2", json!({}), t0));
        assert_eq!(c.runs.ended(&k, t0), None);
        // Too late: asked again.
        c.runs.hold(k.clone(), run("c3"));
        assert!(c.runs.release(&k, "c3", json!({}), t0));
        assert_eq!(c.runs.ended(&k, t0 + ENDED_FOR + Duration::from_secs(1)), None);
        assert_eq!(c.runs.ended("package {\"action\":\"update\"}", t0), None, "only the same call");
    }

    /// The same session: a stray word voided the spoken question, so the card took only a click, yet KAgent said
    /// "Say confirm" again and each "confirm" did nothing; the model's retries with other arguments added cards.
    #[tokio::test]
    async fn a_void_question_says_why_and_stale_cards_are_taken() {
        let c = VoiceConfirm::default();
        let up = json!({"action": "upgrade"});
        let a = root("upgrade the system's packages (apt)");
        let t0 = Instant::now();
        c.step("package", &up, &a, t0);
        c.hear_at("Allora.", t0);
        c.utterance_end();
        let Step::Ask(v) = c.step("package", &up, &a, t0) else { panic!() };
        assert_eq!(v["say"], "Something else was said after my question, so I ask again. I want to do this: upgrade the system's packages (apt). Say confirm to go ahead, or no.");
        c.hear_at("Yes.", t0);
        c.utterance_end();
        let Step::Ask(v) = c.step("package", &up, &a, t0) else { panic!() };
        assert!(v["say"].as_str().unwrap().starts_with("A yes does not count for a root action: only the word confirm does. I want to do this"), "{v}");
        let Step::Ask(v) = c.step("package", &up, &a, t0) else { panic!() };
        assert!(v["say"].as_str().unwrap().starts_with("I want to do this"), "said once: {v}");
        // A confirm in the first utterance after the new question still runs it.
        assert_eq!(c.hear_at("confirm", t0), Some(crate::live::approve::Answer::Yes));
        assert_eq!(c.step("package", &up, &a, t0), Step::Run);
        // The held runs of the tool that are stale go; another tool's and the fresh one stay.
        let k = key("package", &up);
        c.runs.hold(k.clone(), run("c1"));
        c.runs.hold(key("package", &json!({"action": "upgrade", "name": "upgrade"})), run("c2"));
        c.runs.hold(key("shell", &json!({"command": "x"})), run("c3"));
        let taken: Vec<String> = c.runs.take_where("package", |key, _| key != k).into_iter().map(|(call, _)| call.id).collect();
        assert_eq!(taken, vec!["c2".to_string()]);
        assert!(c.runs.take(&k).is_some() && c.runs.take(&key("shell", &json!({"command": "x"}))).is_some());
    }

    #[test]
    fn the_note_says_only_kagents_words() {
        assert_eq!(
            ended_note("upgrade the system's packages (apt).", "error"),
            "[KAgent: the root action you asked about ended: upgrade the system's packages (apt): it failed. Its result is in the chat. Tell the owner in one sentence; do not call it again and do not ask him to confirm it again.]"
        );
        assert!(ended_note("x", "ok").contains("it finished") && ended_note("x", "denied").contains("denied and did not run"));
    }
}
