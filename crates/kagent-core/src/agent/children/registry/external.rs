//! What a coder's stream tells its card (`Agent::coder_call`, `coder_said`): the registry's side.

use std::time::Instant;

use chrono::Utc;

use super::{Children, Watch, PROGRESS_EVERY};
use crate::agent::children::{cut, live, ChildStatus, ChildView};

/// What a coder's stream tells the card (`Agent::coder_call`, `coder_said`): the call it started or ended, and what it wrote.
impl Children {
    /// A call of the coder started (`status` `None`) or ended (`Some`): its last action and files. The child to announce, at
    /// most every `PROGRESS_EVERY`, and always at the end of a call.
    pub(crate) fn note_external(&self, id: &str, tool: &str, summary: &str, touched: Option<(String, bool)>, status: Option<live::ActionStatus>) -> Option<(String, ChildView)> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(id)?;
        if child.view.status != ChildStatus::Running {
            return None;
        }
        let now = Utc::now();
        // The coder's process produced an event and KAgent's clock saw it arrive: that fact (and nothing the event says) is its activity.
        child.watch = Watch { active_at: Some(now), noted: false, ran_on: child.watch.ran_on.take() };
        child.view.last_action = Some(live::LastAction { tool: tool.into(), summary: summary.into(), status: status.unwrap_or(live::ActionStatus::Running), at: now });
        if let Some((path, changed)) = touched {
            live::add_touch(&mut child.view.files, path, changed);
        }
        if status.is_none() && child.last_emit.is_some_and(|at| at.elapsed() < PROGRESS_EVERY) {
            return None;
        }
        child.last_emit = Some(Instant::now());
        Some((child.parent.clone(), child.view.clone()))
    }

    /// A line the coder wrote: the tail of its card.
    pub(crate) fn push_tail(&self, id: &str, text: &str) -> Option<(String, ChildView)> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(id)?;
        if child.view.status != ChildStatus::Running {
            return None;
        }
        let line = cut(text.trim(), live::MAX_TAIL_LINE).replace('\n', " ");
        if line.is_empty() {
            return None;
        }
        // A line arrived from the coder's process: its time counts as activity, its words count for nothing.
        child.watch = Watch { active_at: Some(Utc::now()), noted: false, ran_on: child.watch.ran_on.take() };
        child.view.tail.push(line);
        let extra = child.view.tail.len().saturating_sub(live::MAX_TAIL);
        child.view.tail.drain(..extra);
        child.last_emit = Some(Instant::now());
        Some((child.parent.clone(), child.view.clone()))
    }
}
