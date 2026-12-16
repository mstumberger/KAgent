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

    pub(super) fn record(&self) -> Record {
        std::fs::read(self.record_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub(super) fn save_record(&self, record: &Record) -> Result<(), TicketError> {
        let bytes = serde_json::to_vec_pretty(record).map_err(|e| TicketError::Failed(e.to_string()))?;
        kagent_core::atomic::write_with(&self.record_path(), &bytes, kagent_core::atomic::Options::PRIVATE_SYNCED)
            .map_err(|e| TicketError::Failed(format!("cannot write the signals' record: {e}")))
    }

    /// Take one of the plans `do` may start this hour; false when the hour's three are used. The start is written down.
    pub(super) fn take_start(&self, now: DateTime<Utc>) -> bool {
        let _guard = self.lock.lock().unwrap();
        let mut r = self.record();
        r.starts.retain(|t| now - *t < Duration::hours(1));
        if r.starts.len() >= super::DO_PER_HOUR {
            return false;
        }
        r.starts.push(now);
        self.save_record(&r).is_ok()
    }
}

impl Tickets {
    /// Give back a start the desk then refused.
    pub(super) fn refund_start(&self, at: DateTime<Utc>) {
        let _guard = self.lock.lock().unwrap();
        let mut r = self.record();
        if let Some(i) = r.starts.iter().position(|t| *t == at) {
            r.starts.remove(i);
            let _ = self.save_record(&r);
        }
    }
}
