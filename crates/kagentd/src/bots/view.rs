//! The answer of `GET /api/telegram` (api.md section 6).

use serde::Serialize;
use serde_json::Value;

use super::PollState;

/// What `GET /api/telegram` answers (api.md section 6) and `status`, the state of the event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct View {
    pub enabled: bool,
    pub configured: bool,
    pub status: PollState,
    /// The bot the token belongs to; `None` until Telegram was asked.
    pub bot_username: Option<String>,
    pub paired: bool,
    pub chat_id: Option<i64>,
    /// The owner: the account that paired, by id and the name Telegram knows it by.
    pub owner: Option<Value>,
    pub paired_at: Option<String>,
    /// How many updates of strangers were refused, and when the last one came.
    pub strangers: Value,
    pub last_error: Option<String>,
    /// The pairing code still waiting: `{code, expiresAt}`.
    pub pending_code: Option<Value>,
    /// Until when no pairing code is checked, after too many wrong ones.
    pub pairing_locked_until: Option<String>,
}
