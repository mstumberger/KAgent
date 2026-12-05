//! Where a call comes from (`Origin`), as the engine and the audit record name it.

/// Where a call comes from: the chat, voice (a live tool call, or a call inside a turn
/// that was sent with `Via::Voice`), Telegram (a turn started by the owner's message there), or an outside agent
/// (the MCP server).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Origin {
    #[default]
    Chat,
    Voice,
    /// The owner's words from a remote place (bots.md section 10): it is judged like `Voice`, a call that is
    /// `always_ask` or destructive asks in every mode, and nothing it asks is remembered.
    Telegram,
    /// A coding agent outside KAgent, through `kagentd mcp`: every call that is not read-only asks, in every
    /// mode, and no remembered rule satisfies it (tools.md, the per-call assessment).
    Agent,
}

/// What the card of an outside agent's call starts with.
pub const AGENT_SUMMARY_PREFIX: &str = "Outside agent (MCP): ";

impl Origin {
    /// The word of the audit record.
    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Voice => "voice",
            Self::Telegram => "telegram",
            Self::Agent => "agent",
        }
    }

    pub fn of_via(via: crate::protocol::Via) -> Self {
        match via {
            crate::protocol::Via::Voice => Self::Voice,
            crate::protocol::Via::Telegram => Self::Telegram,
            _ => Self::Chat,
        }
    }

    /// The owner speaks from a place that is not the desktop (voice, Telegram): what asks there asks every time.
    pub fn is_remote(self) -> bool {
        matches!(self, Self::Voice | Self::Telegram)
    }
}
