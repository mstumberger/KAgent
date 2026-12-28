//! The events that started no run (triggers.md section 5): the decision record of a schedule (`tasks::store::policy`), the last 200 of a
//! trigger in `<data>/triggers/decisions/<trigger>.jsonl`. What a stranger can cause at will is counted in one line per reason, so it cannot push
//! the others out.

use std::path::PathBuf;

use chrono::{DateTime, Local};
use kagent_core::atomic::{write_with, Options};

use super::filter::{FORK, STRANGER};
use crate::tasks::store::decisions::record;
use crate::tasks::store::policy::{Decision, Word};

const MAX_DECISIONS: usize = 200;

pub struct Log {
    dir: PathBuf,
}

impl Log {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, trigger: &str) -> PathBuf {
        self.dir.join(format!("{trigger}.jsonl"))
    }

    /// Oldest first; a line that cannot be read is left out.
    pub fn list(&self, trigger: &str) -> Vec<Decision> {
        let text = std::fs::read_to_string(self.path(trigger)).unwrap_or_default();
        text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// `key`: only of a checked event. A decision strangers can cause takes the place of the last one with its reason, and any decision the place
    /// of the same one about the same event right before it; both with a count.
    pub fn note(&self, trigger: &str, now: DateTime<Local>, word: Word, reason: String, key: Option<String>, run: Option<String>) {
        tracing::info!(trigger, decision = %word, "an event started no run: {reason}");
        let mut all = self.list(trigger);
        let mut new = Decision { key, ..record(now, now, word, reason, run) };
        let of_strangers = word == Word::InvalidEvent || (word == Word::Filtered && [FORK, STRANGER].contains(&new.reason.as_str()));
        let alike = |d: &Decision| d.decision == new.decision && d.reason == new.reason;
        let before = if of_strangers { all.iter().rposition(alike) } else { all.len().checked_sub(1).filter(|i| alike(&all[*i]) && all[*i].key == new.key) };
        if let Some(i) = before {
            new.count = Some(all.remove(i).count.unwrap_or(1).saturating_add(1));
        }
        all.push(new);
        let from = all.len().saturating_sub(MAX_DECISIONS);
        let text: String = all[from..].iter().filter_map(|d| serde_json::to_string(d).ok()).map(|l| l + "\n").collect();
        if let Err(e) = std::fs::create_dir_all(&self.dir).and_then(|()| write_with(&self.path(trigger), text.as_bytes(), Options::PRIVATE)) {
            tracing::warn!(trigger, "the decision could not be written: {e}");
        }
    }

    pub fn remove(&self, trigger: &str) {
        let _ = std::fs::remove_file(self.path(trigger));
    }
}
