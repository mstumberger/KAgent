//! What the registry remembers of a child's activity, and the questions about its silence (agents.md section 2a, plan T8).

use chrono::{DateTime, Utc};

use super::{Children, Inner};
use crate::agent::children::ChildStatus;

/// What the daemon remembers of a child's activity (agents.md section 2a).
#[derive(Default)]
pub(in crate::agent::children) struct Watch {
    /// Its last model request or tool call; its start before either.
    pub(in crate::agent::children) active_at: Option<DateTime<Utc>>,
    /// The parent was told of the silence that runs now.
    pub(in crate::agent::children) noted: bool,
    /// The model its turn ran on (set at the start of each turn).
    pub(in crate::agent::children) ran_on: Option<String>,
}

impl Children {
    /// Child `id` made a model request at `at`: its silence ends (agents.md section 2a). Its turn runs on `model`.
    pub(crate) fn active(&self, id: &str, at: DateTime<Utc>, model: &str) {
        if let Some(child) = self.lock().children.get_mut(id) {
            child.watch = Watch { active_at: Some(at), noted: false, ran_on: Some(model.to_string()) };
        }
    }

    /// The model child `id` ran on last, when it made a request.
    pub(in crate::agent::children) fn ran_on(&self, id: &str) -> Option<String> {
        self.lock().children.get(id).and_then(|c| c.watch.ran_on.clone())
    }

    /// The running, watched children quiet since `after` before `now` whose parent was not told of this silence: marked told.
    /// `(parent, title, id, whole minutes of quiet)`, in the order they were started.
    pub(in crate::agent::children) fn silent(&self, now: DateTime<Utc>, after: chrono::Duration) -> Vec<(String, String, String, i64)> {
        let mut inner = self.lock();
        let Inner { order, children, .. } = &mut *inner;
        let mut out = Vec::new();
        for id in order.iter() {
            let Some(c) = children.get_mut(id) else { continue };
            if c.view.status != ChildStatus::Running || !c.job.watched || c.watch.noted {
                continue;
            }
            let Some(since) = c.watch.active_at else { continue };
            if now - since >= after {
                c.watch.noted = true;
                out.push((c.parent.clone(), c.view.title.clone(), c.view.id.clone(), (now - since).num_minutes()));
            }
        }
        out
    }
}
