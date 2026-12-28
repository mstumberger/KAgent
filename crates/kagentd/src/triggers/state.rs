//! What a trigger remembers between events (`<data>/triggers/state/<trigger>.json`): what the poll has seen, the one kept event and the
//! mismatch that is shown. A file that is missing or cannot be read is an empty state: the next poll only records, and the receipts stand.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::{DateTime, Local, Utc};
use kagent_core::atomic::{write_with, Options};
use kagent_core::workflow::event::Event;
use serde::{Deserialize, Serialize};

use super::seal::Seal;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct State {
    pub queued: Option<Queued>,
    pub mismatch: Option<Mismatch>,
    pub polled_at: Option<DateTime<Utc>>,
    /// When its repositories are read again, also after a restart, and why they could not be read.
    pub poll: Option<Poll>,
    /// By `owner/name`.
    pub seen: BTreeMap<String, RepoSeen>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Poll {
    pub again: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// The one event `overlap: queue_one` keeps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Queued {
    pub at: DateTime<Local>,
    pub event: Event,
    pub depth: u32,
    /// Signed like a receipt: it starts a run later.
    #[serde(default)]
    pub mac: String,
}

impl Queued {
    pub fn signed(trigger: &str, at: DateTime<Local>, event: Event, depth: u32, seal: &Seal) -> Option<Self> {
        let q = Self { at, event, depth, mac: String::new() };
        let mac = seal.of("trigger kept event", trigger, &(q.at.to_utc(), &q.event, q.depth))?;
        Some(Self { mac, ..q })
    }

    pub fn holds(&self, trigger: &str, seal: &Seal) -> bool {
        seal.holds("trigger kept event", trigger, &(self.at.to_utc(), &self.event, self.depth), &self.mac)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mismatch {
    pub at: DateTime<Local>,
    pub key: String,
}

/// A repository as the last reading left it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepoSeen {
    /// GitHub's id of the repository at the first reading.
    pub id: String,
    /// The first reading: what is older is no event.
    pub since: DateTime<Utc>,
    pub pulls: BTreeMap<u32, PullSeen>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PullSeen {
    pub head: String,
    /// The commit whose checks were seen failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<String>,
    pub updated: DateTime<Utc>,
}

pub struct States {
    dir: PathBuf,
    /// One change of a file at a time.
    lock: Mutex<()>,
}

impl States {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, lock: Mutex::new(()) }
    }

    fn path(&self, trigger: &str) -> PathBuf {
        self.dir.join(format!("{trigger}.json"))
    }

    pub fn get(&self, trigger: &str) -> State {
        let text = std::fs::read(self.path(trigger)).unwrap_or_default();
        serde_json::from_slice(&text).unwrap_or_default()
    }

    pub fn change(&self, trigger: &str, f: impl FnOnce(&mut State)) {
        let _one = self.lock.lock().unwrap();
        let mut state = self.get(trigger);
        f(&mut state);
        let saved = serde_json::to_vec(&state).map_err(std::io::Error::from).and_then(|text| {
            std::fs::create_dir_all(&self.dir)?;
            write_with(&self.path(trigger), &text, Options::PRIVATE_SYNCED)
        });
        if let Err(e) = saved {
            tracing::warn!(trigger, "what the trigger has seen could not be saved: {e}");
        }
    }

    pub fn remove(&self, trigger: &str) {
        let _one = self.lock.lock().unwrap();
        let _ = std::fs::remove_file(self.path(trigger));
    }
}
