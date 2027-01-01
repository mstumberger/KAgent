//! The messages that were not read (mail-watch.md section 9): the last 200 decisions of a watch in
//! `<data>/mail-watch/decisions/<watch>.jsonl`. What a stranger can cause at will is one line per reason with a count, so a flood of mail
//! cannot push the other decisions out. No line holds a subject, a body or the address of a sender that was refused.

use std::path::PathBuf;

use chrono::{DateTime, Local};
use kagent_core::atomic::{write_with, Options};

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

    fn path(&self, watch: &str) -> PathBuf {
        self.dir.join(format!("{watch}.jsonl"))
    }

    /// Oldest first; a line that cannot be read is left out.
    pub fn list(&self, watch: &str) -> Vec<Decision> {
        let text = std::fs::read_to_string(self.path(watch)).unwrap_or_default();
        text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// `reason` is a fixed sentence. `key`: only of a message that passed the sender's checks.
    pub fn note(&self, watch: &str, now: DateTime<Local>, word: Word, reason: &str, key: Option<String>) {
        tracing::info!(watch, decision = %word, "a message was not read: {reason}");
        let mut all = self.list(watch);
        let mut new = Decision { key, ..record(now, now, word, reason.to_string(), None) };
        let of_strangers = matches!(word, Word::Filtered | Word::InvalidMessage | Word::TooLarge | Word::TooOld | Word::TooMany);
        let alike = |d: &Decision| d.decision == new.decision && d.reason == new.reason;
        let before = if of_strangers { all.iter().rposition(alike) } else { all.len().checked_sub(1).filter(|i| alike(&all[*i]) && all[*i].key == new.key) };
        if let Some(i) = before {
            new.count = Some(all.remove(i).count.unwrap_or(1).saturating_add(1));
        }
        all.push(new);
        let from = all.len().saturating_sub(MAX_DECISIONS);
        let text: String = all[from..].iter().filter_map(|d| serde_json::to_string(d).ok()).map(|l| l + "\n").collect();
        if let Err(e) = std::fs::create_dir_all(&self.dir).and_then(|()| write_with(&self.path(watch), text.as_bytes(), Options::PRIVATE)) {
            tracing::warn!(watch, "the decision could not be written: {e}");
        }
    }
}
