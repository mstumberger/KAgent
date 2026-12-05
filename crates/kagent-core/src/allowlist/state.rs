//! The list as the permission engine holds it: the active entries (set by the daemon from its store, which checked
//! each), the runs the list allowed by call id (for the audit record), and the daemon's sink that counts a use and makes
//! the card's Always entry. The task-local `LISTED` hands the matched run to the shell tool: a model cannot set it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use super::Entry;

/// A call the list allowed: the entry, the command text it was matched on, and what runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedRun {
    pub entry: String,
    pub command: String,
    pub argv: Vec<String>,
}

tokio::task_local! {
    /// Set by the agent around the shell tool's `call` when the list allowed it (allow-list.md section 1.2).
    pub static LISTED: Option<ListedRun>;
}

impl ListedRun {
    /// The run the list allowed for this command in the current task, if any.
    pub fn current(command: &str) -> Option<ListedRun> {
        LISTED.try_with(|l| l.clone()).ok().flatten().filter(|l| l.command == command && !l.argv.is_empty())
    }
}

/// The daemon's side: the store.
pub trait AllowSink: Send + Sync {
    /// The list allowed a run of this entry: count it.
    fn used(&self, id: &str);
    /// The owner clicked Always on a card for this exact command: the narrowest entry, its id, or why not.
    fn remember(&self, command: &str) -> Result<String, String>;
}

#[derive(Default)]
pub struct AllowListState {
    entries: RwLock<Arc<Vec<Entry>>>,
    runs: Mutex<HashMap<String, String>>,
    sink: RwLock<Option<Arc<dyn AllowSink>>>,
}

impl AllowListState {
    pub fn entries(&self) -> Arc<Vec<Entry>> {
        self.entries.read().unwrap().clone()
    }

    /// The active entries (the daemon passes only those that passed `recheck`).
    pub fn set_entries(&self, entries: Vec<Entry>) {
        *self.entries.write().unwrap() = Arc::new(entries);
    }

    pub fn set_sink(&self, sink: Arc<dyn AllowSink>) {
        *self.sink.write().unwrap() = Some(sink);
    }

    /// The list allowed `call_id` by `entry`: kept for the audit record, and counted.
    pub fn note_run(&self, call_id: &str, entry: &str) {
        self.runs.lock().unwrap().insert(call_id.to_string(), entry.to_string());
        if let Some(sink) = self.sink.read().unwrap().clone() {
            sink.used(entry);
        }
    }

    /// The entry that allowed `call_id`, once (the audit record takes it).
    pub fn take_run(&self, call_id: &str) -> Option<String> {
        self.runs.lock().unwrap().remove(call_id)
    }

    /// The card's Always for a shell command, through the daemon's store.
    pub fn remember(&self, command: &str) -> Result<String, String> {
        match self.sink.read().unwrap().clone() {
            Some(sink) => sink.remember(command),
            None => Err("no store for the allow list".into()),
        }
    }
}
