//! How the last turn of a conversation ended (api.md section 21). It is kept in the meta, never in the messages: no model sees it, it is not
//! counted in `messageCount` and compaction ignores it.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Where an error text is cut.
pub const ERROR_CHARS: usize = 300;

/// What the daemon says of a turn that was running when it stopped.
pub const RESTARTED: &str = "the daemon was restarted while this turn ran";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LastStatus {
    /// Written at the start of a turn, so a restart can tell one that was cut off; the chat draws nothing for it.
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastTurn {
    pub turn_id: String,
    pub status: LastStatus,
    /// Plain text: redacted and cut (`ERROR_CHARS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// `quota`, `key`, `busy`, `down` or `other`; only with an error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// The model asked last, `<providerId>::<modelId>`; empty before the first request.
    #[serde(default)]
    pub model: String,
    pub at: DateTime<Utc>,
    /// The work the owner stopped (a `cancelled` turn before) is still paused after this turn, which only answered small talk
    /// (agent-loop.md H.2a); carried into the `running` record of the next turn, so a restart keeps it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    /// The turn was started by the owner's own message (`TurnOpts::by_owner`): a turn tried again is what it was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_owner: bool,
    /// The Paired device that started the turn (remote.md section 10.2); absent: the machine itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by: Option<crate::audit::remote::RemoteOrigin>,
}
