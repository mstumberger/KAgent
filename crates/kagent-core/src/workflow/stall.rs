//! The stall limit (workflows.md section 17.7). Filled in by the part that builds it; until then no worker is ever judged stalled.

use std::sync::Arc;

use chrono::{DateTime, Utc};

use super::budget::Hold;
use super::engine::Engine;
use super::model::Run;

impl Engine {
    pub(super) fn stall_start(&self, _run: &str, _task: &str, _session: &str) {}

    pub(super) fn stall_gate(&self, _run: &Run, _task: &str, _session: &str, _now: DateTime<Utc>) -> Option<Hold> {
        None
    }

    pub(super) fn call_made(self: &Arc<Self>, _session: &str, _tool: &str, _hash: u64, _touched: Option<(String, bool)>) {}
}
