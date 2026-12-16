//! `<data>/ticket-signals.json` (config.md section 31b): what the window was told once, the proposals the owner refused, and the plans
//! `do` started in the last hour. Beside `<data>/tickets/`, not in it: the store reads every `.json` file there as a project.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::super::{TicketError, Tickets};

const KEEP: usize = 500;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Record {
    pub said: Vec<String>,
    pub refused: Vec<String>,
    pub starts: Vec<DateTime<Utc>>,
}

/// Remember `id` once, the oldest ids going first.
pub fn remember(list: &mut Vec<String>, id: &str) {
    if !list.iter().any(|x| x == id) {
        list.push(id.to_string());
        if list.len() > KEEP {
            list.drain(..list.len() - KEEP);
        }
    }
}

impl Tickets {
    pub(super) fn record_path(&self) -> std::path::PathBuf {
        self.dir.parent().unwrap_or(&self.dir).join("ticket-signals.json")
    }

    /// The record; none when there is no file yet, and an error when there is one that cannot be read: it is not replaced by an empty
    /// one (that would forget what was said and what `do` started in the last hour).
    pub(super) fn record(&self) -> Result<Record, TicketError> {
        match std::fs::read(self.record_path()) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| TicketError::Failed(format!("{} cannot be read: {e}", self.record_path().display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Record::default()),
            Err(e) => Err(TicketError::Failed(format!("{} cannot be read: {e}", self.record_path().display()))),
        }
    }

    pub(super) fn save_record(&self, record: &Record) -> Result<(), TicketError> {
        let bytes = serde_json::to_vec_pretty(record).map_err(|e| TicketError::Failed(e.to_string()))?;
        kagent_core::atomic::write_with(&self.record_path(), &bytes, kagent_core::atomic::Options::PRIVATE_SYNCED)
            .map_err(|e| TicketError::Failed(format!("cannot write the signals' record: {e}")))
    }

    /// Take one of the plans `do` may start this hour; false when the hour's three are used. The start is written down.
    pub(super) fn take_start(&self, now: DateTime<Utc>) -> bool {
        let _guard = self.lock.lock().unwrap();
        // A record that cannot be read counts the cap as used: `do` starts nothing until the owner looks at it.
        let Ok(mut r) = self.record() else { return false };
        r.starts.retain(|t| now - *t < Duration::hours(1));
        if r.starts.len() >= super::DO_PER_HOUR {
            return false;
        }
        r.starts.push(now);
        self.save_record(&r).is_ok()
    }
}

impl Tickets {
    /// The owner's click on a damaged record: `ticket-signals.json` is moved aside to `ticket-signals.json.damaged-<time>` (kept, never
    /// deleted), and the next look starts a new record. A record that can be read, or none, is not moved (409).
    pub(super) fn set_aside_record(&self, now: DateTime<Utc>) -> Result<std::path::PathBuf, TicketError> {
        let _guard = self.lock.lock().unwrap();
        let path = self.record_path();
        if !path.exists() || self.record().is_ok() {
            return Err(TicketError::Limit("the record of the signals can be read: nothing was set aside".into()));
        }
        let aside = path.with_file_name(format!("ticket-signals.json.damaged-{}", now.format("%Y%m%dT%H%M%S%.6fZ")));
        if aside.exists() {
            return Err(TicketError::Limit(format!("{} exists already: try again", aside.display())));
        }
        std::fs::rename(&path, &aside).map_err(|e| TicketError::Failed(format!("cannot set {} aside: {e}", path.display())))?;
        Ok(aside)
    }

    /// Give back a start the desk then refused.
    pub(super) fn refund_start(&self, at: DateTime<Utc>) {
        let _guard = self.lock.lock().unwrap();
        let Ok(mut r) = self.record() else { return };
        if let Some(i) = r.starts.iter().position(|t| *t == at) {
            r.starts.remove(i);
            let _ = self.save_record(&r);
        }
    }
}
