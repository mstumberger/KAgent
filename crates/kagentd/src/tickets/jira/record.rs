//! What a ticket keeps of its Jira issue, and what is sent (tickets.md sections 16.2 and 16.2.1): the ticket's own text only, secrets taken
//! out, with a digest the owner's confirm must carry.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::super::Ticket;
use super::settings::JiraMirror;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordState {
    /// Written before the first request to Jira: its label is looked up before any new create.
    Creating,
    /// The issue is known.
    Mirrored,
}

/// The field `jira` of a ticket. Written by the owner's mirror routes only; never read from a body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub state: RecordState,
    pub label: String,
    pub site: String,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// `<the REST address>/browse/<key>`, built by KAgent; empty when the backend's site address is not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    pub at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sent_digest: String,
}

impl Record {
    pub fn mirrored_key(&self) -> Option<&str> {
        match self.state {
            RecordState::Mirrored => self.key.as_deref(),
            RecordState::Creating => None,
        }
    }
}

/// What will be sent, as the owner sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub summary: String,
    pub description: String,
    pub digest: String,
    /// Something that looked like a secret was taken out.
    pub removed: bool,
    /// How many hidden characters (zero-width, bidi controls) were taken out: what is sent is what is shown.
    pub hidden: usize,
}

/// A character that shows nothing or turns the text around: zero-width spaces and joiners, marks, bidi embeddings and isolates, the
/// word joiner and its kin, the byte order mark (U+200B-200F, U+202A-202E, U+2060-2069, U+FEFF).
pub fn hidden_char(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// The first 16 hex of the sha-256 of the parts, each followed by a zero byte.
pub fn digest(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The ticket's description, then its `doneWhen` lines under "Done when:". Never its notes, history, links or context.
pub fn description_of(t: &Ticket) -> String {
    let mut out = t.description.trim_end().to_string();
    if !t.done_when.is_empty() {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str("Done when:");
        for line in &t.done_when {
            out.push_str("\n- ");
            out.push_str(line);
        }
    }
    out
}

/// What is sent for `t` under `cfg`: hidden characters taken out first (so a secret split by one is still found, and the digest is of
/// what is shown), then secrets (`redact`: the daemon's token redactor; then `secrets::scrub`).
pub fn preview(t: &Ticket, cfg: &JiraMirror, redact: &dyn Fn(&str) -> String) -> Preview {
    let mut hidden = 0;
    let mut visible = |s: &str| -> String {
        let out: String = s.chars().filter(|c| !hidden_char(*c)).collect();
        hidden += s.chars().count() - out.chars().count();
        out
    };
    let (raw_summary, raw_description) = (visible(&t.title), visible(&description_of(t)));
    let clean = |s: &str| kagent_core::secrets::scrub(&redact(s));
    let (summary, description) = (clean(&raw_summary), clean(&raw_description));
    let removed = summary != raw_summary || description != raw_description;
    let digest = digest(&[&cfg.project, &cfg.issue_type, &summary, &description]);
    Preview { summary, description, digest, removed, hidden }
}

/// The digest of an issue's summary and description as read from Jira (what the owner saw before an update).
pub fn remote_digest(summary: &str, description: &str) -> String {
    digest(&[summary, description])
}

/// A new label: `kagent-<key in lower case>-<8 random hex>`.
pub fn new_label(key: &str) -> String {
    let key: String = key.to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(30).collect();
    format!("kagent-{key}-{:08x}", rand::random::<u32>())
}
