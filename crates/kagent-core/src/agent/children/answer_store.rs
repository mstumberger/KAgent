//! The answer fact of a subagent (agents.md section 12.5 and 12.8): what code read from its answer, one file per child session
//! in `<data>/answers`, 0600. The raw answer is not copied. Reading it again takes no model: the check is a pure function.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::contract::{self, Extracted, OutputContract};
use crate::agent::Agent;
use crate::atomic::{write_with_async, Options};
use crate::protocol::Role;

/// The longest value on the parent's `Fields:` line (agents.md section 12.7).
const SHOWN_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerFact {
    pub v: u32,
    pub session: String,
    pub profile: String,
    pub contract_hash: String,
    pub at: DateTime<Utc>,
    pub valid: bool,
    pub problems: Vec<String>,
    /// `null` for a field that is missing or of the wrong type.
    pub fields: BTreeMap<String, Value>,
    pub missing: Vec<String>,
    pub retried: bool,
}

impl AnswerFact {
    pub fn new(session: &str, profile: &str, c: &OutputContract, read: Extracted, retried: bool) -> Self {
        let valid = read.valid();
        Self { v: 1, session: session.into(), profile: profile.into(), contract_hash: contract::hash(c), at: Utc::now(), valid, problems: read.problems, fields: read.fields, missing: read.missing, retried }
    }
}

/// Where the facts are kept (`None`: not kept).
#[derive(Default)]
pub(super) struct AnswerStore {
    dir: Mutex<Option<PathBuf>>,
}

impl AnswerStore {
    pub(super) fn set_dir(&self, dir: PathBuf) {
        *self.dir.lock().unwrap() = Some(dir);
    }

    /// The file of `session`; `None` for an id that is not a plain name, so none reaches another path.
    fn path(&self, session: &str) -> Option<PathBuf> {
        let plain = !session.is_empty() && session.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        let dir = self.dir.lock().unwrap().clone()?;
        plain.then(|| dir.join(format!("{session}.json")))
    }

    async fn save(&self, fact: &AnswerFact) -> anyhow::Result<()> {
        let Some(path) = self.path(&fact.session) else { return Ok(()) };
        if let Some(dir) = path.parent() {
            tokio::fs::create_dir_all(dir).await?;
            tokio::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).await?;
        }
        Ok(write_with_async(&path, serde_json::to_vec(fact)?, Options::PRIVATE).await?)
    }

    async fn load(&self, session: &str) -> Option<AnswerFact> {
        let raw = tokio::fs::read(self.path(session)?).await.ok()?;
        serde_json::from_slice(&raw).ok()
    }

    async fn remove(&self, session: &str) {
        if let Some(path) = self.path(session) {
            let _ = tokio::fs::remove_file(path).await;
        }
    }
}

impl Agent {
    /// Where the answer facts of subagents are written (the daemon: `<data>/answers`).
    pub fn set_answers_dir(&self, dir: impl Into<PathBuf>) {
        self.children.answers().set_dir(dir.into());
    }

    /// The stored fact of a subagent's session.
    pub async fn answer_fact(&self, session_id: &str) -> Option<AnswerFact> {
        self.children.answers().load(session_id).await
    }

    pub(super) async fn keep_answer(&self, fact: &AnswerFact) {
        if let Err(e) = self.children.answers().save(fact).await {
            tracing::warn!(session_id = fact.session, "the answer fact was not written: {e:#}");
        }
    }

    pub(super) async fn remove_answer(&self, session_id: &str) {
        self.children.answers().remove(session_id).await;
    }

    /// The stored last answer of `session_id` read against `c` as it is now. Nothing is stored and no model is asked.
    pub async fn read_answer_again(&self, session_id: &str, profile: &str, c: &OutputContract) -> anyhow::Result<AnswerFact> {
        let messages = self.messages(session_id).await?;
        let answer = messages.iter().rev().find(|m| m.role == Role::Assistant && !m.content.trim().is_empty()).map(|m| m.content.clone()).unwrap_or_default();
        Ok(AnswerFact::new(session_id, profile, c, contract::extract(&answer, c), false))
    }

    /// The data line of a report (agents.md section 12.7): the values through the daemon's redactor and cut. JSON keeps a line
    /// break inside a string as `\n`, so a value cannot forge a line of the report.
    pub(super) fn fields_line(&self, fact: &AnswerFact) -> String {
        let shown: Vec<String> = fact
            .fields
            .iter()
            .map(|(name, value)| {
                let value = match value {
                    Value::String(s) => Value::String(self.redacted(s).chars().take(SHOWN_CHARS).collect()).to_string(),
                    other => self.redacted(&other.to_string()).chars().take(SHOWN_CHARS).collect(),
                };
                format!("{name}={}", value.replace(['\u{2028}', '\u{2029}'], " "))
            })
            .collect();
        format!("Fields: {}", shown.join(", "))
    }
}
