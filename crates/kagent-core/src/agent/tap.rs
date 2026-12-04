//! A tap on the model answers of every session (workflows.md section 14): the engine of workflow runs hears what each answer of a
//! worker's loop said, so it can count it against the run and the task. Nothing here stores anything and `usage.sqlite` is untouched.

use std::sync::{Arc, Mutex};

use super::Agent;
use crate::workflow::usage::Reported;

/// Called with the session and what one answer (or one report of a coder) said.
pub type UsageTap = Arc<dyn Fn(&str, Reported) + Send + Sync>;

#[derive(Default)]
pub(crate) struct TapSlot(Mutex<Option<UsageTap>>);

impl Agent {
    /// The one listener of the answers of every session (the workflow engine's). Replaces an earlier one.
    pub fn set_usage_tap(&self, tap: UsageTap) {
        *self.tap.0.lock().unwrap() = Some(tap);
    }

    /// Tell the listener what a session's answer said (called by the loop, and by a coder's end).
    pub fn tap_usage(&self, session_id: &str, reported: Reported) {
        let tap = self.tap.0.lock().unwrap().clone();
        if let Some(tap) = tap {
            tap(session_id, reported);
        }
    }
}
