//! The common in-memory form of an imported session (import.md section 2): what a reader hands out, one entry at a time.

use chrono::{DateTime, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Claude,
    Zcode,
    Copilot,
}

impl Source {
    /// The word of the command line, the API and the stored meta.
    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Zcode => "zcode",
            Self::Copilot => "copilot",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Zcode => "ZCode",
            Self::Copilot => "Copilot CLI",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "claude" => Some(Self::Claude),
            "zcode" => Some(Self::Zcode),
            "copilot" => Some(Self::Copilot),
            _ => None,
        }
    }

    pub const ALL: [Source; 3] = [Self::Claude, Self::Zcode, Self::Copilot];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    /// `input` is the arguments as compact JSON text.
    ToolCall { name: String, input: String },
    ToolResult { name: String, text: String, is_error: bool },
    Image,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub role: Role,
    pub part: Part,
    pub at: Option<DateTime<Utc>>,
}

/// What a reader learned beside the entries.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub title: Option<String>,
    /// The working folder the session ran in, as the source says it.
    pub folder: Option<String>,
    pub started: Option<DateTime<Utc>>,
    pub updated: Option<DateTime<Utc>>,
    /// Entries handed out.
    pub entries: usize,
    /// Lines or rows that could not be read: skipped and counted.
    pub bad_lines: usize,
    /// Lines or rows looked at, bad or not (a file of only bad lines is a format KAgent does not know).
    pub lines: usize,
    /// A record of a shape KAgent knows was seen.
    pub recognized: bool,
    /// The session is a subagent's (it is not imported by itself).
    pub subagent: bool,
}

impl Summary {
    pub fn touch(&mut self, at: Option<DateTime<Utc>>) {
        if let Some(at) = at {
            self.started = Some(self.started.map_or(at, |s| s.min(at)));
            self.updated = Some(self.updated.map_or(at, |u| u.max(at)));
        }
    }
}

/// The reason a source is not read at all.
pub fn unknown_format(source: Source) -> String {
    format!("this version of {} stores sessions in a way KAgent does not know yet", source.label())
}

pub fn compact(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => String::new(),
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
