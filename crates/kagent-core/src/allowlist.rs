//! The allow list of commands of the `shell` tool (docs/specs/allow-list.md, U3): entries of one program plus fixed,
//! anchored argument patterns, checked when the owner adds them (`check`), and matched on the PARSED command, never on
//! its text (`matching`). Only the owner's routes change the list; this module never writes it.

use serde::{Deserialize, Serialize};

mod check;
mod matching;
mod program;
mod refuse;
mod state;
mod words;

pub use check::{check_entry, literal_entry, recheck, MAX_ARGS, MAX_ENTRIES, MAX_REST};
pub use matching::{match_command, Matched};
pub use program::{resolve_program, FIXED_PATH};
pub use refuse::{holds_sensitive, program_refusal, sensitive};
pub use state::{AllowListState, AllowSink, ListedRun, LISTED};
pub use words::{entry_words, pattern_words};

/// One argument's pattern (allow-list.md section 2.1). No free regex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Pattern {
    /// Exactly this word.
    Literal { value: String },
    /// Exactly one of these words.
    OneOf { values: Vec<String> },
    /// Decimal digits only, from `min` to `max`.
    Integer { min: u64, max: u64 },
    /// An absolute path that resolves under this folder (stored resolved).
    Path { under: String },
    /// A simple name: `[A-Za-z0-9_][A-Za-z0-9._+@:-]{0,127}`.
    Name {},
}

/// After the fixed arguments: 0 to `max` more, each matching `pattern`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rest {
    pub pattern: Pattern,
    pub max: u32,
}

/// Where an entry came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// The editor in Settings -> Tools.
    #[default]
    Owner,
    /// The owner's click on a card's Always (the exact command).
    Card,
    /// Carried over from an Always rule of the shell tool (allow-list.md section 7).
    Migrated,
}

/// An entry of the list, as stored in `<config>/allow-list.json`. A field nobody knows refuses the entry: without it the entry would match
/// another command than the one it was written for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    /// The absolute, resolved path of the program.
    pub program: String,
    #[serde(default)]
    pub args: Vec<Pattern>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest: Option<Rest>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub source: Source,
    #[serde(default)]
    pub added_at: String,
    #[serde(default)]
    pub uses: u64,
    #[serde(default)]
    pub last_used: Option<String>,
}

/// What the owner sends to add or edit an entry: the program as typed (a bare name or an absolute path).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EntryInput {
    pub program: String,
    #[serde(default)]
    pub args: Vec<Pattern>,
    #[serde(default)]
    pub rest: Option<Rest>,
    #[serde(default)]
    pub note: String,
}

impl Entry {
    /// The fields of an entry, as the file has them.
    pub const FIELDS: [&'static str; 9] = ["id", "program", "args", "rest", "note", "source", "addedAt", "uses", "lastUsed"];

    /// The same program and patterns (an entry is not added twice).
    pub fn same_rule(&self, other: &Entry) -> bool {
        self.program == other.program && self.args == other.args && self.rest == other.rest
    }
}

/// A new entry id: `al_` and 8 hex digits.
pub fn new_id() -> String {
    format!("al_{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_match;
