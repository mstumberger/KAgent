//! `hand_off {words}` (factory.md section 4): the live model's one way to hand work off. The daemon finds the owner's own words,
//! interviews him one question at a time and makes the ticket; the live model asks the questions out loud and starts nothing.

pub mod fields;
pub mod interview;
pub mod subject;
pub mod words;

#[cfg(test)]
mod session_cf7e90a7;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_subject;

use std::sync::Arc;

use serde_json::{json, Value};
use tokio::sync::mpsc;

use kagent_core::permission::voice_work::HAND_OFF;
use kagent_core::protocol::{Message, ToolCall, Via};
use kagent_core::tool::ToolSpec;

use super::noise::Heard;
use super::protocol::{self, FunctionCall};
use crate::AppState;
pub use interview::{global, Reply};

/// The declaration of `hand_off` (tools.md section 24a).
pub fn spec() -> ToolSpec {
    ToolSpec {
        name: HAND_OFF.into(),
        description: "Hand work the owner asks for (code, a fix, a feature, research, anything for a project or this computer) to the daemon: it asks what is missing, one question at a time, and makes the ticket. Pass the owner's exact words, also his answer to a question it asked.".into(),
        input_schema: json!({
            "type": "object",
            "required": ["words"],
            "properties": {"words": {"type": "string", "description": "the owner's exact words, in his language"}}
        }),
    }
}

/// A `hand_off` call of the live model, off the audio loop: it may wait up to `interview::WAIT` for the transcript.
pub(super) fn spawn(st: Arc<AppState>, session: String, c: FunctionCall, id: String, out: mpsc::UnboundedSender<Value>, tool_tx: mpsc::UnboundedSender<Value>, calls: Arc<super::brain::Calls>, heard: Arc<Heard>) {
    crate::live::phone::spawn(async move {
        let _ = out.send(json!({"type": "tool", "callId": id, "name": HAND_OFF, "state": "started"}));
        let words = c.args.get("words").and_then(Value::as_str).unwrap_or("").to_string();
        let redact = st.agent.services().and_then(|s| s.redact.read().unwrap().clone());
        let redact = move |t: &str| redact.as_ref().map_or_else(|| t.to_string(), |f| f(t));
        // The outcome told last comes first: his "go", "later" or question is about that ticket (factory.md section 6.6).
        let said = heard.clone();
        let reply = match subject::global().resolve(&st.desk, &st.tickets, &session, &words, &move || said.text(), interview::WAIT).await {
            Some(r) => r,
            None => global().hand_off(&st.tickets, &session, &words, &move || heard.text(), &redact, interview::WAIT).await,
        };
        calls.finish(&id);
        let result = reply.json();
        // The call stays in the conversation, as every call of the live model.
        let call = ToolCall { id: id.clone(), name: HAND_OFF.into(), input: c.args.clone() };
        let failed = matches!(reply, Reply::NotDone { .. });
        let record = vec![Message::assistant(String::new(), vec![call.clone()]).with_via(Via::Voice), Message::tool_result(&call, result.to_string(), failed)];
        if let Err(e) = st.agent.append_external(&session, record).await {
            tracing::warn!("could not store the hand_off call: {e:#}");
        }
        let _ = out.send(json!({"type": "tool", "callId": id, "name": HAND_OFF, "state": if failed { "denied" } else { "ok" }}));
        let _ = tool_tx.send(protocol::tool_response(&[(&c.id, HAND_OFF, result)]));
    });
}

/// The owner said something in the live session: an interview question and an outcome may be answered now.
pub fn heard(session: &str) {
    global().heard(session);
    subject::global().heard(session);
}

/// The live model called `hand_off` in this turn.
pub fn called(session: &str) {
    global().called(session);
    subject::global().called(session);
}

/// A live turn ended: the interview's sentence to say once when the owner changed the subject (section 4.6).
pub fn turn_end(session: &str) -> Option<String> {
    subject::global().turn_end(session);
    global().turn_end(session)
}

/// A question of the interview or an outcome waits for the owner's answer.
pub fn waits(session: &str) -> bool {
    global().open(session) || subject::global().waits(session)
}
