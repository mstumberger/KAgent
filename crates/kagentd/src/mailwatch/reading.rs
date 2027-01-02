//! Which messages are being read at this moment (mail-watch.md section 6 rule 5): one reading per receipt at a time, the watch's own and
//! Read now alike. It is kept in memory only. The mark is gone when its holder is dropped, so a reading that ended, was aborted or
//! panicked never leaves one.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use kagent_core::protocol::AgentEvent;
use tokio::sync::broadcast;

pub struct Reading {
    keys: Arc<Mutex<HashSet<String>>>,
    events: broadcast::Sender<AgentEvent>,
}

/// The right to read one message, for as long as it is held.
pub struct Mark {
    key: String,
    keys: Arc<Mutex<HashSet<String>>>,
    events: broadcast::Sender<AgentEvent>,
}

impl Reading {
    pub fn new(events: broadcast::Sender<AgentEvent>) -> Self {
        Self { keys: Arc::default(), events }
    }

    /// Tell the open pages that what they show of a watch changed (`mailWatchChanged`).
    pub fn changed(&self) {
        let _ = self.events.send(AgentEvent::MailWatchChanged);
    }

    /// The mark of the receipt `key`; none: it is being read already.
    pub fn enter(&self, key: &str) -> Option<Mark> {
        let free = self.keys.lock().unwrap_or_else(PoisonError::into_inner).insert(key.to_string());
        free.then(|| Mark { key: key.to_string(), keys: self.keys.clone(), events: self.events.clone() })
    }

    pub fn has(&self, key: &str) -> bool {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner).contains(key)
    }
}

impl Drop for Mark {
    /// The mark goes first and the event after, so whoever asks for the list then sees that nothing is read any more.
    fn drop(&mut self) {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.key);
        let _ = self.events.send(AgentEvent::MailWatchChanged);
    }
}
