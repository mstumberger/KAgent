//! A deleted conversation's media jobs (media.md section 9.2; review 2 of media jobs, SH5): the request that deletes it never waits on a
//! download or on the provider. Each job is ended under its own lock; a lock a poll still holds after 2 s is left to the runner, which
//! forgets that job when the poll is done. The provider's cancel and delete go from a task of their own.

use std::sync::Arc;
use std::time::Duration;

use super::sink_of;
use crate::media::Media;
use crate::usage::media_jobs::{JobRow, JobSet, OPEN};

/// How long the deletion waits for a poll in progress.
pub const LOCK_WAIT: Duration = Duration::from_secs(2);

impl Media {
    /// A conversation that is deleted cancels its open jobs first (money counted: decision 4; a `downloading` one was paid, so no hold is
    /// left, review S2) and its rows go with it.
    pub async fn forget_session_jobs(self: &Arc<Self>, session: &str) {
        let mut ended = Vec::new();
        let mut busy = Vec::new();
        for row in self.usage.counters.jobs(Some(session)) {
            let lock = self.job_lock(&row.id);
            let held = tokio::time::timeout(LOCK_WAIT, lock.lock_owned()).await;
            match held {
                Ok(_guard) => ended.extend(self.forget_locked(&row.id)),
                Err(_) => {
                    // A poll in progress: the job ends now (every move names the states it comes from, so the poll's own move loses and
                    // leaves nothing), and the runner removes the row when the poll lets go of the lock.
                    ended.extend(self.forget_locked(&row.id));
                    self.doomed.lock().unwrap().insert(row.id.clone());
                    busy.push(row.id);
                }
            }
        }
        self.usage.counters.jobs_forget_but(session, &busy);
        self.clean_later(ended);
    }

    /// Ends one job of a deleted conversation and removes its download, without calling the provider: the row to clean there (an open
    /// job that was cancelled, or a `paid_not_stored` one kept until now for the Retry, review S3), if any.
    fn forget_locked(self: &Arc<Self>, id: &str) -> Option<JobRow> {
        let row = self.usage.counters.job(id)?;
        sink_of(self, &row).clear();
        if OPEN.contains(&row.state.as_str()) {
            let set = JobSet { error: Some("the conversation was deleted".into()), ..Default::default() };
            return self.end_quiet(&row, &row.state, "cancelled", set, true).flatten();
        }
        (row.state == "paid_not_stored").then_some(row)
    }

    /// The provider is asked to forget these jobs from a task of its own: nobody waits on it.
    fn clean_later(self: &Arc<Self>, rows: Vec<JobRow>) {
        if rows.is_empty() {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            for row in rows {
                if row.state == "paid_not_stored" {
                    if let (false, Ok(adapter)) = (row.remote_id.is_empty(), me.job_adapter(&row.provider)) {
                        let _ = adapter.delete(&row.remote_id).await;
                    }
                } else {
                    me.clean_at_provider(&row).await;
                }
            }
        });
    }

    /// Called by every tick: the jobs of a deleted conversation that a poll held are forgotten once their lock is free. A result that came
    /// in meanwhile is removed with the conversation's folder when the conversation is gone.
    pub(super) async fn forget_doomed(self: &Arc<Self>) {
        let ids: Vec<String> = self.doomed.lock().unwrap().iter().cloned().collect();
        for id in ids {
            let lock = self.job_lock(&id);
            let Ok(_guard) = lock.try_lock() else { continue };
            self.doomed.lock().unwrap().remove(&id);
            let Some(row) = self.usage.counters.job(&id) else { continue };
            sink_of(self, &row).clear();
            self.usage.counters.job_forget(&id);
            if self.sessions.meta(&row.session).await.is_err() {
                let _ = std::fs::remove_dir_all(self.sessions.artifacts_dir(&row.session));
            }
            self.job_locks.lock().unwrap().remove(&id);
        }
    }
}
