//! What a review reads of one session (factory.md section 9.2): its stored messages, numbered from 1 in the order of the session file,
//! and the audit records whose `sessionId` is the session (`audit.jsonl` and its sealed files, config.md section 6).

use std::path::Path;

use kagent_core::protocol::{Message, Role, Via};
use kagent_core::session::{SessionMeta, SessionStore};
use serde_json::Value;

/// One audit record of the session, as far as a review needs it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AuditLine {
    /// `approval` or `toolCall`.
    pub kind: String,
    pub call_id: String,
    pub tool: String,
    /// The card's summary (an approval).
    pub summary: String,
    /// `allowOnce`, `allowSession`, `allowAlways`, `deny`, `answer` (an approval).
    pub decision: String,
    /// `click`, `voice`, ... (an approval).
    pub via: String,
    /// `ok`, `error`, `denied`, ... (a call).
    pub status: String,
}

impl AuditLine {
    pub fn allowed(&self) -> bool {
        self.kind == "approval" && self.decision.starts_with("allow")
    }

    pub fn failed(&self) -> bool {
        self.kind == "toolCall" && matches!(self.status.as_str(), "error" | "denied" | "cancelled")
    }
}

/// A session as a review reads it.
#[derive(Debug, Clone)]
pub struct Source {
    pub meta: SessionMeta,
    pub messages: Vec<Message>,
    pub audit: Vec<AuditLine>,
}

impl Source {
    /// The message of number `n` (1-based).
    pub fn message(&self, n: usize) -> Option<&Message> {
        n.checked_sub(1).and_then(|i| self.messages.get(i))
    }

    /// The number of the assistant message that holds the call `id`.
    pub fn call_message(&self, id: &str) -> Option<usize> {
        self.messages.iter().position(|m| m.role == Role::Assistant && m.tool_calls.iter().any(|c| c.id == id)).map(|i| i + 1)
    }

    /// The number of the result of the call `id`.
    pub fn result_message(&self, id: &str) -> Option<usize> {
        self.messages.iter().position(|m| m.role == Role::Tool && m.tool_call_id.as_deref() == Some(id)).map(|i| i + 1)
    }
}

/// `src` with every text redacted (the messages, the inputs of the calls, the audit summaries): what code finds and what the run reads
/// are made from this, so a secret is in no signal, excerpt, finding or ticket.
pub fn redacted(src: Source, redact: &dyn Fn(&str) -> String) -> Source {
    fn value(v: &Value, redact: &dyn Fn(&str) -> String) -> Value {
        match v {
            Value::String(s) => Value::String(redact(s)),
            Value::Array(a) => Value::Array(a.iter().map(|x| value(x, redact)).collect()),
            Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), value(x, redact))).collect()),
            other => other.clone(),
        }
    }
    let messages = src
        .messages
        .into_iter()
        .map(|mut m| {
            m.content = redact(&m.content);
            for c in &mut m.tool_calls {
                c.input = value(&c.input, redact);
            }
            m
        })
        .collect();
    let audit = src.audit.into_iter().map(|mut a| {
        a.summary = redact(&a.summary);
        a
    }).collect();
    Source { meta: src.meta, messages, audit }
}

/// A message of the owner: role user, typed, spoken or from Telegram (a note, a subagent's report or a task's prompt is not his).
pub fn is_owner(m: &Message) -> bool {
    m.role == Role::User && matches!(m.via, Via::Text | Via::Voice | Via::Telegram)
}

/// Read the session `id` and its audit records.
pub async fn load(store: &SessionStore, audit_log: &Path, id: &str) -> anyhow::Result<Source> {
    let meta = store.meta(id).await?;
    let messages = store.load_messages(id).await?;
    let audit = audit_of(audit_log, id);
    Ok(Source { meta, messages, audit })
}

/// The audit records of `session`, oldest first: the sealed files, then the live one.
pub fn audit_of(live: &Path, session: &str) -> Vec<AuditLine> {
    let needle = format!("\"sessionId\":{}", Value::String(session.to_string()));
    let mut out = Vec::new();
    for file in kagent_core::audit::sealed_siblings(live).into_iter().chain(std::iter::once(live.to_path_buf())) {
        let Ok(raw) = std::fs::read_to_string(&file) else { continue };
        for line in raw.lines().filter(|l| l.contains(&needle)) {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            if v.get("sessionId").and_then(Value::as_str) != Some(session) {
                continue;
            }
            let kind = v.get("kind").and_then(Value::as_str).unwrap_or_default();
            if kind != "approval" && kind != "toolCall" {
                continue;
            }
            let d = v.get("data").cloned().unwrap_or(Value::Null);
            let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
            out.push(AuditLine { kind: kind.into(), call_id: s("callId"), tool: s("tool"), summary: s("summary"), decision: s("decision"), via: s("via"), status: s("status") });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::audit::{AuditKind, AuditLog};
    use serde_json::json;

    #[test]
    fn only_the_records_of_the_session_are_read_and_only_approvals_and_calls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::open(&path).unwrap();
        log.append(AuditKind::Approval, "s1", json!({"callId": "c1", "tool": "coder_run", "summary": "run claude", "decision": "allowOnce", "via": "voice"})).unwrap();
        log.append(AuditKind::ToolCall, "s2", json!({"callId": "c9", "tool": "shell", "status": "ok"})).unwrap();
        log.append(AuditKind::ToolCall, "s1", json!({"callId": "c1", "tool": "coder_run", "status": "error"})).unwrap();
        log.append(AuditKind::Hook, "s1", json!({"x": 1})).unwrap();
        let lines = audit_of(&path, "s1");
        assert_eq!(lines.len(), 2);
        assert!(lines[0].allowed() && lines[0].via == "voice" && lines[0].summary == "run claude");
        assert!(lines[1].failed() && lines[1].call_id == "c1");
        assert!(audit_of(&dir.path().join("none.jsonl"), "s1").is_empty());
    }
}
