//! The history of coding agents as the core sees it (coders.md section 7): a conversation Claude Code or Codex kept on this machine,
//! the strict form of its id, and the ids a run of KAgent uses now. The daemon reads the tools' folders (`kagentd/src/coders/index.rs`)
//! behind `CoderLauncher`; the core never opens them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::super::Agent;
use super::CoderTool;

/// What a resume was approved on (coders.md section 7.3): the length and the time of the conversation's file, and the device and inode
/// of its folder. The start compares them again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub len: u64,
    pub modified: std::time::SystemTime,
    pub folder: Option<(u64, u64)>,
}

/// The conversation a run continues: its whole id, and what the owner approved it on (`None`: a caller with no card, checked at the
/// start all the same).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Resume {
    pub id: String,
    pub stamp: Option<Stamp>,
}

impl From<String> for Resume {
    fn from(id: String) -> Self {
        Self { id, stamp: None }
    }
}

impl From<&str> for Resume {
    fn from(id: &str) -> Self {
        Self { id: id.to_string(), stamp: None }
    }
}

/// Where a conversation is now (coders.md section 7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionState {
    /// A run of KAgent that waits or runs uses it.
    #[serde(rename = "running")]
    Running,
    /// Another program has it open, names it, or wrote it in the last 120 seconds.
    #[serde(rename = "in use")]
    InUse,
    #[serde(rename = "folder gone")]
    FolderGone,
    #[serde(rename = "idle")]
    Idle,
}

impl SessionState {
    pub fn word(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::InUse => "in use",
            Self::FolderGone => "folder gone",
            Self::Idle => "idle",
        }
    }
}

/// One conversation of a coding tool. Its title is redacted and is untrusted data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoderSession {
    pub tool: CoderTool,
    /// A canonical UUID in lower case (`is_session_id`).
    pub id: String,
    pub title: String,
    /// The folder it ran in, when the file or its name says it.
    pub folder: Option<String>,
    /// The known project the folder is or is inside.
    pub project: Option<String>,
    pub updated: Option<DateTime<Utc>>,
    /// The child session of the run of KAgent that made it.
    pub kagent: Option<String>,
    pub state: SessionState,
    /// What the resume is approved on (the daemon's, never shown).
    #[serde(skip)]
    pub stamp: Option<Stamp>,
    /// Why it is never resumed, when the daemon knows (a Codex conversation that could write other folders).
    #[serde(skip)]
    pub refusal: Option<String>,
}

/// What the index gives: the conversations, newest first, whether the walk was cut by its bounds, and what was skipped and why.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoderHistory {
    pub sessions: Vec<CoderSession>,
    pub cut: bool,
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skipped {
    pub file: String,
    pub reason: String,
}

/// The refusal of a conversation a run of KAgent uses now.
pub const ALREADY_RUNNING: &str = "already running: a run of KAgent uses this conversation now; wait for its report or stop it";
/// The refusal of a conversation another program has.
pub const IN_USE: &str = "in use: another program has this conversation open, wrote it a moment ago, or (Codex) works in its folder now; close it there first";
/// A resume whose conversation or folder changed between the owner's approval and the start (coders.md section 7.3).
pub const CHANGED: &str = "changed since you approved it: the conversation went on or its folder changed; ask again";

/// Whether `id` is a session id: a canonical UUID (`8-4-4-4-12` hexadecimal digits). Only such an id reaches a command line.
pub fn is_session_id(id: &str) -> bool {
    let groups: Vec<&str> = id.split('-').collect();
    groups.len() == 5 && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Whether `prefix` may name a session: 8 to 36 characters of a UUID's alphabet (hex digits and `-`).
pub fn is_session_prefix(prefix: &str) -> bool {
    (8..=36).contains(&prefix.len()) && prefix.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// The one conversation `wanted` names among `all` (the whole id or a unique prefix, any case).
pub fn find_session<'a>(all: &'a [CoderSession], wanted: &str) -> Result<&'a CoderSession, String> {
    let wanted = wanted.trim().to_ascii_lowercase();
    if !is_session_prefix(&wanted) {
        return Err("a session id is a UUID, or 8 or more of its first characters".into());
    }
    if let Some(exact) = all.iter().find(|s| s.id == wanted) {
        return Ok(exact);
    }
    let mut hits = all.iter().filter(|s| s.id.starts_with(&wanted));
    match (hits.next(), hits.next()) {
        (Some(one), None) => Ok(one),
        (Some(_), Some(_)) => Err(format!("'{wanted}' is the start of more than one conversation: give more of its id")),
        _ => Err(format!("no conversation '{wanted}' of a coding agent on this machine")),
    }
}

impl Agent {
    /// The tools' conversation ids that a run of KAgent uses now: the `coder.sessionId` and `coder.resume` of every coder run that
    /// waits or runs.
    pub async fn coder_sessions_in_use(&self) -> Vec<String> {
        let mut ids = Vec::new();
        for (_, view) in self.coder_runs() {
            if view.status.ended() {
                continue;
            }
            if let Ok(meta) = self.store.meta(&view.id).await {
                if let Some(coder) = meta.coder {
                    ids.extend(coder.session_id.into_iter().chain(coder.resume).map(|i| i.to_ascii_lowercase()));
                }
            }
        }
        ids.sort();
        ids.dedup();
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str) -> CoderSession {
        CoderSession { tool: CoderTool::Claude, id: id.into(), title: String::new(), folder: None, project: None, updated: None, kagent: None, state: SessionState::Idle, stamp: None, refusal: None }
    }

    #[test]
    fn only_a_canonical_uuid_is_a_session_id() {
        assert!(is_session_id("0199a213-81c0-7800-8aa1-bbab2a035a53"));
        assert!(is_session_id("0199A213-81C0-7800-8AA1-BBAB2A035A53"));
        for bad in ["", "0199a213", "0199a213-81c0-7800-8aa1-bbab2a035a5", "0199a213-81c0-7800-8aa1-bbab2a035a53x", "0199a213_81c0-7800-8aa1-bbab2a035a53", "--resume", "0199a213-81c0-7800-8aa1-bbab2a035a5;", "../../../etc/passwd", "agent-1234"] {
            assert!(!is_session_id(bad), "{bad}");
        }
    }

    #[test]
    fn a_prefix_names_one_conversation_or_is_refused() {
        let all = [session("0199a213-81c0-7800-8aa1-bbab2a035a53"), session("0199a213-ffff-7800-8aa1-bbab2a035a53"), session("1234abcd-81c0-7800-8aa1-bbab2a035a53")];
        assert_eq!(find_session(&all, "1234ABCD").unwrap().id, all[2].id, "a unique prefix, any case");
        assert_eq!(find_session(&all, "0199a213-81c0-7800-8aa1-bbab2a035a53").unwrap().id, all[0].id, "the whole id");
        assert!(find_session(&all, "0199a213").unwrap_err().contains("more than one"), "two share it");
        assert!(find_session(&all, "1234abc").unwrap_err().contains("8 or more"), "too short");
        assert!(find_session(&all, "1234abcd; rm -rf /").unwrap_err().contains("UUID"), "other characters");
        assert!(find_session(&all, "ffffffff").unwrap_err().contains("no conversation"));
    }
}
