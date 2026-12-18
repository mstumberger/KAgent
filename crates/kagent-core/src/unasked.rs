//! Two rules of the loop about what the owner did NOT ask (docs/specs/agent-loop.md section H):
//! a bare acknowledgement is not a request, and a vague question right after a failure is about that failure.
//! Pure functions over words and the stored history; the loop and the live voice bridge call them.

mod small_talk;

use serde_json::Value;

pub use small_talk::{asks_to_go_on, is_small_talk, STOPPED_REFUSAL};

use crate::protocol::{Message, Role};

/// Words of an acknowledgement of information. An utterance that is only these (one to four words) is bare.
/// "yes", "sure", "do it" and "go ahead" are not here: they answer a proposal and the words around them are a request.
const ACK: &[&str] = &[
    "ok", "okay", "okey", "k", "kk", "alright", "right", "fine", "good", "great", "cool", "nice", "thanks", "thank", "you", "thx", "got", "it", "i", "see", "understood", "noted", "aha", "mhm", "hmm", "uh", "huh", "yep",
    "hvala", "v", "redu", "razumem", "lepo", "ok", "dobro",
];

/// What a vague question can be (after the fillers are dropped).
const VAGUE: &[&str] = &[
    "what's going on", "what is going on", "what's happening", "what is happening", "what happened", "what's wrong", "what is wrong", "what went wrong", "what's the problem", "what is the problem", "what's up", "what now", "why", "why not", "and", "so",
    "kaj se dogaja", "kaj je narobe", "kaj se je zgodilo", "zakaj", "kaj zdaj",
];

/// Words in front of a vague question that add nothing.
pub(crate) const FILLER: &[&str] = &["so", "well", "and", "ok", "okay", "now", "then", "hey", "uh", "um", "but", "tell", "me", "also", "torej", "no"];

/// Words after a vague question that add nothing ("what happened now?").
const TRAILING: &[&str] = &["now", "then", "here", "again", "anyway", "exactly"];

pub(crate) fn words(text: &str) -> Vec<String> {
    text.replace(['\u{2019}', '\u{2018}'], "'")
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// Is the whole utterance an acknowledgement ("Ok.", "okay thanks", "got it")?
pub fn is_acknowledgement(text: &str) -> bool {
    let w = words(text);
    (1..=4).contains(&w.len()) && w.iter().all(|x| ACK.contains(&x.as_str()))
}

/// Is the whole utterance a vague question ("So, what happened?")?
pub fn is_vague_question(text: &str) -> bool {
    let w = words(text);
    if w.is_empty() || w.len() > 8 {
        return false;
    }
    let start = w.iter().take_while(|x| FILLER.contains(&x.as_str())).count();
    // Only fillers left ("so?"): the question is "so", which VAGUE names too.
    let rest = if start == w.len() {
        w[w.len() - 1..].join(" ")
    } else {
        let end = w.len() - w.iter().rev().take_while(|x| TRAILING.contains(&x.as_str())).count().min(w.len() - start - 1);
        w[start..end].join(" ")
    };
    VAGUE.contains(&rest.as_str())
}

/// Does the last thing the assistant said ask the owner something or propose an action? Its last 240 characters
/// hold a question mark, or an offer in words ("say yes", "shall I", "want me to", "should I", "would you like").
pub fn asks_the_owner(assistant_text: &str) -> bool {
    let t = assistant_text.trim();
    let tail: String = t.chars().rev().take(240).collect::<Vec<_>>().into_iter().rev().collect();
    let low = tail.to_lowercase();
    tail.contains('?') || ["say yes", "shall i", "want me to", "should i", "would you like", "do you want", "let me know"].iter().any(|p| low.contains(p))
}

/// The tools that answer "how is the machine": the health scan, the doctor and the system overview.
pub fn is_status_summary(tool: &str, input: &Value) -> bool {
    match tool {
        "doctor" | "system_info" => true,
        "health" => matches!(input.get("action").and_then(Value::as_str), None | Some("scan")),
        _ => false,
    }
}

/// What the owner's words are, judged against what came before.
#[derive(Debug, Clone, PartialEq)]
pub enum Unasked {
    /// "Ok." after information: no request, every call is refused.
    Acknowledgement,
    /// A vague question after a call that failed: status summaries are refused. The failure's tool and first line.
    VagueAfterFailure { tool: String, line: String },
    /// A vague question when a status summary was given a moment ago: status summaries are refused.
    VagueRepeat,
    /// Small talk after the owner stopped the work (agent-loop.md H.2a): every call is refused.
    Stopped,
}

const REPEAT_WINDOW: usize = 14;
/// A failure counts as "just before" within this many stored messages.
const FAILURE_WINDOW: usize = 6;

/// `heard`: the owner's words of this turn. `before`: the stored messages before them. `None`: nothing to enforce.
pub fn judge(heard: &str, before: &[Message]) -> Option<Unasked> {
    if is_acknowledgement(heard) {
        let said = before.iter().rev().find(|m| m.role == Role::Assistant && !m.content.trim().is_empty());
        return said.is_none_or(|m| !asks_the_owner(&m.content)).then_some(Unasked::Acknowledgement);
    }
    if !is_vague_question(heard) {
        return None;
    }
    // The failure just before: the latest tool result of the last few messages failed. (A live voice turn stores its tool
    // calls before the owner's words of that turn, so the position of the owner's message cannot be the border.)
    let near = &before[before.len().saturating_sub(FAILURE_WINDOW)..];
    if let Some(m) = near.iter().rev().find(|m| m.role == Role::Tool).filter(|m| m.is_error) {
        let line = m.content.lines().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(160).collect();
        return Some(Unasked::VagueAfterFailure { tool: m.tool_name.clone().unwrap_or_default(), line });
    }
    let recent = &before[before.len().saturating_sub(REPEAT_WINDOW)..];
    recent.iter().any(|m| m.role == Role::Tool && !m.is_error && m.tool_name.as_deref().is_some_and(|n| is_status_summary(n, &Value::Null))).then_some(Unasked::VagueRepeat)
}

impl Unasked {
    /// Why this call is refused, in the words the model reads; `None`: the call may run.
    pub fn refuses(&self, tool: &str, input: &Value) -> Option<String> {
        match self {
            Unasked::Stopped => Some(STOPPED_REFUSAL.into()),
            Unasked::Acknowledgement => Some("not executed: the owner only acknowledged what you said; that is not a request. Answer in a few words, or ask what they want. If you meant to propose an action, ask it as a question and wait for their answer.".into()),
            Unasked::VagueAfterFailure { tool: failed, line } if is_status_summary(tool, input) => Some(format!("not executed: the owner is asking about the failure just before ('{failed}' failed: {line}). Explain what failed and why, from its result, and say what could be done. Run a machine status check only when the owner asks for one.")),
            Unasked::VagueRepeat if is_status_summary(tool, input) => Some("not executed: the machine summary was given a moment ago and nothing was asked about it since. Ask the owner what they mean, or answer from the summary you have.".into()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ToolCall;
    use serde_json::json;

    fn call(name: &str) -> ToolCall {
        ToolCall { id: "c1".into(), name: name.into(), input: json!({}) }
    }

    #[test]
    fn a_bare_acknowledgement_is_told_from_a_request() {
        for yes in ["Ok.", "okay", "OK, thanks.", "Thank you!", "got it", "I see.", "Hvala.", "v redu", "Ok ok ok"] {
            assert!(is_acknowledgement(yes), "{yes}");
        }
        for no in ["Ok, do it", "ok restart it", "yes", "Ok. What about swap?", "", "ok ok ok ok ok", "thanks for the swap list, now close it", "go ahead"] {
            assert!(!is_acknowledgement(no), "{no}");
        }
    }

    #[test]
    fn a_vague_question_is_told_from_a_real_one() {
        for vague in ["So, what happened?", "What is going on", "what happened?", "And what's the problem?", "kaj se dogaja?", "Why?", "so?", "what is going on here exactly"] {
            assert!(is_vague_question(vague), "{vague}");
        }
        for real in ["Why is the sidebar empty?", "What is using swap?", "what happened to the disk", "how is my machine"] {
            assert!(!is_vague_question(real), "{real}");
        }
    }

    #[test]
    fn what_the_assistant_said_last_decides_if_ok_answers_it() {
        let before = |said: &str| vec![Message::user("hello"), Message::assistant(said, vec![])];
        // Information: the acknowledgement is not a request.
        assert_eq!(judge("Ok.", &before("Swap is at 70 percent.")), Some(Unasked::Acknowledgement));
        // The first words of a session.
        assert_eq!(judge("Ok.", &[]), Some(Unasked::Acknowledgement));
        // A proposal asked as a question: "Ok." is the answer.
        assert_eq!(judge("Ok.", &before("Swap is at 70 percent. Shall I look at which programs hold it?")), None);
        assert_eq!(judge("Ok.", &before("I can restart the service. Say yes to go ahead.")), None);
        // A tool-only assistant message in between does not hide the question before it.
        let mut h = before("Do you want me to check?");
        h.push(Message::assistant("", vec![call("health")]));
        assert_eq!(judge("okay", &h), None);
        // Not an acknowledgement: nothing to judge.
        assert_eq!(judge("Ok, do it", &before("Swap is at 70 percent.")), None);
    }

    #[test]
    fn a_vague_question_after_a_failure_is_about_the_failure() {
        let c = call("terminal");
        let h = vec![Message::user("write to the console"), Message::assistant("", vec![c.clone()]), Message::tool_result(&c, "xdotool is not installed\nmore", true), Message::assistant("I cannot type.", vec![])];
        let v = judge("So, what happened?", &h).unwrap();
        assert_eq!(v, Unasked::VagueAfterFailure { tool: "terminal".into(), line: "xdotool is not installed".into() });
        assert!(v.refuses("health", &json!({"action": "scan"})).unwrap().contains("xdotool is not installed"));
        assert!(v.refuses("doctor", &json!({})).is_some() && v.refuses("system_info", &json!({})).is_some());
        // Only status summaries are held back: the tool that explains or looks further still runs.
        assert!(v.refuses("health", &json!({"action": "explain", "id": "x"})).is_none());
        assert!(v.refuses("journal", &json!({})).is_none() && v.refuses("terminal", &json!({})).is_none());
        // A failure from an earlier turn does not count.
        let mut older = h.clone();
        for q in ["what is the time", "and the date", "and the year"] {
            older.push(Message::user(q));
            older.push(Message::assistant("An answer.", vec![]));
        }
        assert_eq!(judge("what happened?", &older), None);
        // A live turn stores its tool calls before the owner's words of that turn.
        let live = vec![Message::assistant("", vec![c.clone()]), Message::tool_result(&c, "no window found", true), Message::user("write it"), Message::assistant("I could not.", vec![])];
        assert!(matches!(judge("what happened?", &live), Some(Unasked::VagueAfterFailure { .. })));
    }

    #[test]
    fn a_summary_just_given_is_not_given_again_to_a_vague_question() {
        let c = call("health");
        let h = vec![Message::user("how is it"), Message::assistant("", vec![c.clone()]), Message::tool_result(&c, "score 85", false), Message::assistant("Score 85.", vec![])];
        let v = judge("So, what happened?", &h).unwrap();
        assert_eq!(v, Unasked::VagueRepeat);
        assert!(v.refuses("health", &json!({})).is_some() && v.refuses("memory_search", &json!({})).is_none());
        // No summary before: the first vague question gets one.
        assert_eq!(judge("So, what happened?", &[Message::user("hi"), Message::assistant("Hello.", vec![])]), None);
        assert!(Unasked::Acknowledgement.refuses("health", &json!({})).is_some() && Unasked::Acknowledgement.refuses("anything", &json!({})).is_some());
    }
}
