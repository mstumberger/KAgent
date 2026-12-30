//! The built-in tasks (health.md section 9.1): tasks KAgent keeps itself. The settings are the truth; `sync_builtin` writes the task from them.

use super::*;
use crate::tasks::schedule::Schedule;

/// What a built-in task is made from.
pub struct Builtin<'a> {
    pub key: &'a str,
    pub id: &'a str,
    pub title: &'a str,
    pub what: &'a str,
    pub kind: &'a str,
    pub schedule: Schedule,
    pub enabled: bool,
}

impl TaskStore {
    /// Make the task when the file lacks it, and set its schedule and switch from the settings. True when something changed.
    pub fn sync_builtin(&self, b: Builtin, now: DateTime<Local>) -> bool {
        let mut inner = self.inner.lock().unwrap();
        let changed = match inner.tasks.iter().position(|t| t.builtin.as_deref() == Some(b.key)) {
            Some(i) => {
                let task = &mut inner.tasks[i];
                let moved = task.schedule.as_ref() != Some(&b.schedule);
                let flipped = task.enabled != b.enabled;
                let mut changed = moved || flipped || task.title != b.title || task.what != b.what || task.kind != b.kind;
                task.title = b.title.into();
                task.what = b.what.into();
                task.kind = b.kind.into();
                task.enabled = b.enabled;
                if moved || (flipped && b.enabled) || task.next_run.is_none() {
                    task.next_run = b.schedule.next_run(now);
                    changed = true;
                }
                task.schedule = Some(b.schedule);
                changed
            }
            None => {
                let defaults = self.defaults();
                let next_run = b.schedule.next_run(now);
                inner.tasks.push(Task {
                    id: b.id.into(),
                    title: b.title.into(),
                    what: b.what.into(),
                    kind: b.kind.into(),
                    schedule: Some(b.schedule),
                    deliver: Vec::new(),
                    on_approval: defaults.on_approval,
                    session: SessionPolicy::New,
                    timeout_min: 10,
                    enabled: b.enabled,
                    created_at: crate::tasks::schedule::stamp(now),
                    next_run,
                    last_run: None,
                    last_status: None,
                    last_result: None,
                    last_session: None,
                    session_id: None,
                    runs: Vec::new(),
                    runs_before: 0,
                    done: false,
                    builtin: Some(b.key.into()),
                    workflow: None,
                    context_off: Default::default(),
                    policy: Default::default(),
                    decisions: Vec::new(),
                    queued_slot: None,
                });
                true
            }
        };
        if changed {
            self.save(&inner);
        }
        changed
    }

    /// The built-in task of this name.
    pub fn builtin(&self, key: &str) -> Option<Task> {
        self.inner.lock().unwrap().tasks.iter().find(|t| t.builtin.as_deref() == Some(key)).cloned()
    }

    /// Whether the task is running now.
    pub fn is_running(&self, id: &str) -> bool {
        self.inner.lock().unwrap().running.contains_key(id)
    }

    /// The Paired device that ran the task by hand.
    pub fn started_by(&self, id: &str) -> Option<RemoteOrigin> {
        self.inner.lock().unwrap().running.get(id)?.by.clone()
    }

    /// The runs a device `pick` names started by hand (remote.md section 10.2): what cancels each. One that was asked for and has not begun
    /// never begins. The task itself and its schedule stay.
    pub fn runs_started_by(&self, pick: remote::Pick<'_>) -> Vec<CancellationToken> {
        let mut inner = self.inner.lock().unwrap();
        inner.requested.retain(|_, by| !pick(by.as_ref()));
        inner.running.values().filter(|r| pick(r.by.as_ref()) && !r.token.is_cancelled()).map(|r| r.token.clone()).collect()
    }

    /// The kill switch: cancel every running task of this kind. How many were running.
    pub fn stop_kind(&self, kind: &str) -> usize {
        let inner = self.inner.lock().unwrap();
        let mut n = 0;
        for t in inner.tasks.iter().filter(|t| t.kind == kind) {
            if let Some(r) = inner.running.get(&t.id) {
                r.token.cancel();
                n += 1;
            }
        }
        n
    }
}
