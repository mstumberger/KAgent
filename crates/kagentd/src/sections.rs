//! Typed settings sections (foundations.md section 3): the section types, the error a
//! bad one gives, and the readers the daemon uses for the existing sections. A stage
//! that adds a section (config.md section 11) adds its type here and a line in
//! `Settings::validate_sections`.
//!
//! A section is `#[serde(default)]` as a whole, so a missing field takes its value
//! from the type's `Default`: the same values a missing section gives.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings::Settings;

/// How far (edit distance, case ignored) a key may be from a field and still count as
/// that field's typo.
const TYPO_DISTANCE: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionError {
    /// A key within edit distance 2 of a field of the section.
    Typo { key: String, suggestion: String },
    /// The settings key holds something other than an object.
    NotObject { key: String },
    /// A field has a wrong type or value.
    Invalid { key: String, message: String },
}

impl std::fmt::Display for SectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Typo { key, suggestion } => write!(f, "unknown key \"{key}\" (did you mean \"{suggestion}\"?)"),
            Self::NotObject { key } => write!(f, "settings.{key} must be an object"),
            Self::Invalid { key, message } => write!(f, "invalid settings.{key}: {message}"),
        }
    }
}

mod browser;
mod tools;
mod voice;
pub use browser::{AttachTrust, BrowserBackend, BrowserSection};
pub use tools::ToolsSection;
pub use voice::{VoiceAudio, VoiceBrain, VoiceEngine, VoiceSection};

/// settings.tasks: how unattended task runs behave (read from S28 on).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TasksSection {
    pub on_approval: TaskApproval,
    pub deliver: Vec<String>,
    pub timeout_min: u32,
    pub max_concurrent: u32,
}

impl Default for TasksSection {
    fn default() -> Self {
        Self {
            on_approval: TaskApproval::Deny,
            deliver: ["desktop", "session"].iter().map(|c| c.to_string()).collect(),
            timeout_min: 30,
            max_concurrent: 2,
        }
    }
}

/// What an unattended run does when a tool needs approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TaskApproval {
    #[default]
    Deny,
    Wait,
}

impl TasksSection {
    /// A value outside its range makes the settings file invalid: `timeoutMin` 1..=1440,
    /// `maxConcurrent` 1..=8, `deliver` only known channels.
    pub fn validate(&self) -> Result<(), SectionError> {
        check_deliver(&self.deliver).and_then(|_| check_timeout(self.timeout_min)).and_then(|_| check_concurrent(self.max_concurrent)).map_err(|message| SectionError::Invalid { key: "tasks".into(), message })
    }
}

/// The channels a task may deliver to (automations.md section 1): a desktop
/// notification, the session of the run, Telegram (nothing until S29).
pub const DELIVER_CHANNELS: [&str; 3] = ["desktop", "session", "telegram"];

/// `deliver` names known channels only. The same rule for settings.tasks and for a task.
pub fn check_deliver(channels: &[String]) -> Result<(), String> {
    for channel in channels {
        if !DELIVER_CHANNELS.contains(&channel.as_str()) {
            return Err(format!("deliver: unknown channel '{channel}' ({})", DELIVER_CHANNELS.join(", ")));
        }
    }
    Ok(())
}

/// `timeoutMin`: 1..=1440.
pub fn check_timeout(minutes: u32) -> Result<(), String> {
    (1..=1440).contains(&minutes).then_some(()).ok_or_else(|| format!("timeoutMin must be between 1 and 1440, not {minutes}"))
}

/// `maxConcurrent`: 1..=8.
pub fn check_concurrent(runs: u32) -> Result<(), String> {
    (1..=8).contains(&runs).then_some(()).ok_or_else(|| format!("tasks.maxConcurrent must be between 1 and 8, not {runs}"))
}

impl Settings {
    /// settings.tasks: how unattended task runs behave (automations.md).
    pub fn tasks_config(&self) -> TasksSection {
        self.section::<TasksSection>("tasks").unwrap_or_default()
    }
}

/// settings.skills (config.md section 11): the skills hidden by name and the budget
/// of the prompt index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SkillsSection {
    /// Names (not paths) hidden from the prompt and from `load_skill`.
    pub disabled: Vec<String>,
    /// 500..=20000.
    pub index_budget_chars: u32,
}

impl SkillsSection {
    /// A budget outside 500..=20000 makes the settings file invalid.
    pub fn validate(&self) -> Result<(), SectionError> {
        if (500..=20000).contains(&self.index_budget_chars) {
            return Ok(());
        }
        Err(SectionError::Invalid { key: "skills".into(), message: "indexBudgetChars must be between 500 and 20000".into() })
    }
}

impl Default for SkillsSection {
    fn default() -> Self {
        Self { disabled: Vec::new(), index_budget_chars: 3000 }
    }
}

/// settings.compaction (config.md section 11): when long conversations are summarized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CompactionSection {
    /// false: the oldest turns are dropped with a note, as before S22.
    pub enabled: bool,
    /// 50..=95: the share of the context window at which the oldest turns are summarized.
    pub threshold_pct: u8,
    /// The soft line works on at most this many tokens of a window (context.md section 4.2): 0 (no cap) or 32768..=4000000.
    pub max_context_tokens: u64,
    /// A tool result over 8,000 bytes is saved to a file and the model gets a preview and a pointer (context.md section 4.7).
    pub big_results_to_file: bool,
    /// A re-read of an unchanged file range answers "unchanged" (context.md section 4.8).
    pub unchanged_reads: bool,
    /// The third identical read-only call of a turn with the same answer twice is not run (context.md section 4.9).
    pub repeat_note: bool,
    /// The cap used instead of `maxContextTokens` for a model with a price greater than zero (compaction.md section 1): 0 (no cap)
    /// or 32768..=4000000.
    pub max_context_tokens_paid: u64,
    /// After a summary, the three latest files the open todo items or the task note name are read again (compaction.md section 9).
    pub restore_files: bool,
}

impl CompactionSection {
    /// A threshold outside 50..=95, or a cap that is neither 0 nor 32768..=4000000, makes the settings file invalid.
    pub fn validate(&self) -> Result<(), SectionError> {
        let invalid = |message: &str| Err(SectionError::Invalid { key: "compaction".into(), message: message.into() });
        if !(50..=95).contains(&self.threshold_pct) {
            return invalid("thresholdPct must be between 50 and 95");
        }
        if self.max_context_tokens != 0 && !(32_768..=4_000_000).contains(&self.max_context_tokens) {
            return invalid("maxContextTokens must be 0 (no cap) or between 32768 and 4000000");
        }
        if self.max_context_tokens_paid != 0 && !(32_768..=4_000_000).contains(&self.max_context_tokens_paid) {
            return invalid("maxContextTokensPaid must be 0 (no cap) or between 32768 and 4000000");
        }
        Ok(())
    }
}

impl Default for CompactionSection {
    fn default() -> Self {
        Self {
            enabled: true,
            threshold_pct: 80,
            max_context_tokens: kagent_core::compact::DEFAULT_MAX_CONTEXT_TOKENS as u64,
            big_results_to_file: true,
            unchanged_reads: true,
            repeat_note: true,
            max_context_tokens_paid: kagent_core::compact::DEFAULT_MAX_CONTEXT_TOKENS_PAID as u64,
            restore_files: true,
        }
    }
}

/// The names of `T`'s fields as they appear in the file (from its default value).
pub(super) fn fields_of<T: Serialize + Default>() -> Vec<String> {
    match serde_json::to_value(T::default()) {
        Ok(Value::Object(o)) => o.keys().cloned().collect(),
        _ => Vec::new(),
    }
}

/// The field `name` is closest to, when that is within `TYPO_DISTANCE` (else `None`:
/// the key is simply unknown and is left alone).
pub(super) fn closest<'a>(name: &str, fields: &'a [String]) -> Option<&'a String> {
    let lower = name.to_lowercase();
    let mut best: Option<(&'a String, usize)> = None;
    for f in fields {
        let d = edit_distance(&lower, &f.to_lowercase());
        if best.is_none_or(|(_, bd)| d < bd) {
            best = Some((f, d));
        }
    }
    best.filter(|(_, d)| *d <= TYPO_DISTANCE).map(|(f, _)| f)
}

/// Levenshtein distance: insertions, deletions and substitutions.
pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let substitute = prev[j] + usize::from(ca != *cb);
            cur.push(substitute.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

impl Settings {
    /// settings.desktop: `{"editor": "vscode", "projectRoots": ["~/SystemInterface"]}`.
    pub fn desktop_prefs(&self) -> kagent_core::tool::DesktopPrefs {
        let d = self.extra.get("desktop");
        let editor = d.and_then(|d| d.get("editor")).and_then(Value::as_str).unwrap_or("").trim().to_string();
        kagent_core::tool::DesktopPrefs {
            editor: if editor == "auto" { String::new() } else { editor },
            project_roots: d
                .and_then(|d| d.get("projectRoots"))
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).filter(|s| !s.trim().is_empty()).collect())
                .unwrap_or_default(),
        }
    }

    /// The agent browser's port and binary. A port outside 1024..=65535 falls back to
    /// the default.
    pub fn browser_config(&self) -> (u16, String) {
        let b = self.section::<BrowserSection>("browser").unwrap_or_default();
        (if (1024..=65535).contains(&b.port) { b.port } else { 9333 }, b.binary)
    }

    /// settings.voice.pauseMedia (default true): pause players during a voice session.
    pub fn voice_pauses_media(&self) -> bool {
        self.section::<VoiceSection>("voice").map(|v| v.pause_media).unwrap_or(true)
    }

    /// settings.skills: hidden skill names and the prompt index budget.
    pub fn skills_config(&self) -> SkillsSection {
        self.section::<SkillsSection>("skills").unwrap_or_default()
    }

    /// settings.tools.declare: which tools a chat model is shown (agent-loop.md section D).
    pub fn declare_mode(&self) -> kagent_core::agent::declare::Declare {
        self.section::<ToolsSection>("tools").unwrap_or_default().declare
    }

    /// settings.compaction: whether, and from what share of the window, long
    /// conversations are summarized.
    pub fn compaction_config(&self) -> CompactionSection {
        self.section::<CompactionSection>("compaction").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
