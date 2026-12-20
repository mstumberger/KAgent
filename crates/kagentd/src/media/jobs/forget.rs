//! A deleted conversation's media jobs (media.md section 9.2; review 2 of media jobs, SH5; review 3, S2): the request that deletes it
//! never waits on a download or on the provider. Each open job is ended under its own lock; a lock a poll still holds after 2 s is kept
//! with the job, and the runner forgets that job when the poll lets go of that very lock. The provider's cancel and delete go from a task of
//! their own. Nothing is said to a conversation that is being deleted.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::session::{SessionOrigin, SessionStore};

use super::{sink_of, Doomed};
use crate::media::Media;
use crate::usage::media_jobs::{JobRow, JobSet, OPEN};

/// How long the deletion and the owner's Cancel wait for a poll in progress.
pub const LOCK_WAIT: Duration = Duration::from_secs(2);

/// How many times a deleted conversation's job is tried to be cancelled while a poll moves it (review 4, S1).
const END_TRIES: usize = 3;

/// A conversation's record as KAgent read it (review 4, M1).
pub enum Record {
    /// The record was read: the conversation's origin.
    Here(SessionOrigin),
    /// The info file is not there: the conversation is gone. Only this counts as gone.
    Gone,
    /// The info file is there and could not be read or parsed (a read error, too many open files, a file an older KAgent cannot parse):
    /// nothing of the conversation is touched; the reason is for the daemon log.
    Unreadable(String),
}

/// The record of `session`: gone only when its info file is not found.
pub async fn record(sessions: &SessionStore, session: &str) -> Record {
    match sessions.meta(session).await {
        Ok(meta) => Record::Here(meta.origin),
        Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound) => Record::Gone,
        Err(e) => Record::Unreadable(e.to_string()),
    }
}

impl Media {
    /// A conversation that is deleted cancels its open jobs first (money counted: decision 4; a `downloading` one was paid, so no hold is
    /// left, review S2) and its rows go with it.
    pub async fn forget_session_jobs(self: &Arc<Self>, session: &str) {
        let mut ended = Vec::new();
        let mut busy = Vec::new();
        for row in self.usage.counters.jobs(Some(session)) {
            if !OPEN.contains(&row.state.as_str()) {
                // An ended job takes no lock, so none is made for it (review 3).
                sink_of(self, &row).clear();
                ended.extend((row.state == "paid_not_stored").then_some(row));
                continue;
            }
            let lock = self.job_lock(&row.id);
            let held = tokio::time::timeout(LOCK_WAIT, lock.clone().lock_owned()).await;
            match held {
                Ok(_guard) => ended.extend(self.forget_open(&row)),
                Err(_) => {
                    // A poll in progress: the job ends now (every move names the states it comes from, so the poll's own move loses and
                    // leaves nothing), and the runner removes the row when the poll lets go of this lock.
                    ended.extend(self.forget_open(&row));
                    self.doomed.lock().unwrap().insert(row.id.clone(), Doomed { session: row.session.clone(), lock });
                    busy.push(row.id);
                }
            }
        }
        self.usage.counters.jobs_forget_but(session, &busy);
        self.clean_later(ended);
    }

    /// Ends one open job of a deleted conversation and removes its download, without calling the provider or telling the conversation:
    /// the row to clean at the provider, if the end won. `seen` is the row as the caller read it; a poll that moved the job meanwhile
    /// (`running` -> `downloading`) makes the cancel lose, so the row is read again and the cancel tried again while it is open, at most
    /// 3 times (review 4, S1).
    pub(crate) fn forget_open(self: &Arc<Self>, seen: &JobRow) -> Option<JobRow> {
        let mut row = seen.clone();
        for _ in 0..END_TRIES {
            if !OPEN.contains(&row.state.as_str()) {
                break;
            }
            sink_of(self, &row).clear();
            let set = JobSet { error: Some("the conversation was deleted".into()), ..Default::default() };
            if let Some(ended) = self.end_quiet(&row, &row.state, "cancelled", set, true, false) {
                return ended;
            }
            row = self.usage.counters.job(&row.id)?;
        }
        None
    }

    /// The provider is asked to forget these jobs from a task of its own: nobody waits on it. A `paid_not_stored` one, kept until now for
    /// the Retry (review S3), is deleted.
    pub(super) fn clean_later(self: &Arc<Self>, rows: Vec<JobRow>) {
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

    /// Called by every tick: a job of a deleted conversation that a poll held is forgotten once that poll lets go of its lock (the same
    /// lock, never a fresh one from the map). A result that came in meanwhile goes with the conversation's folder when the conversation is
    /// gone.
    pub(super) async fn forget_doomed(self: &Arc<Self>) {
        let list: Vec<(String, Doomed)> = self.doomed.lock().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (id, doomed) in list {
            let Ok(_guard) = doomed.lock.try_lock() else { continue };
            self.doomed.lock().unwrap().remove(&id);
            if let Some(row) = self.usage.counters.job(&id) {
                sink_of(self, &row).clear();
                self.usage.counters.job_forget(&id);
            }
            // Only a conversation whose record is not found has its folder removed (review 4, M1).
            if matches!(record(&self.sessions, &doomed.session).await, Record::Gone) {
                let _ = std::fs::remove_dir_all(self.sessions.artifacts_dir(&doomed.session));
            }
        }
    }

    /// A job's lock leaves the map only when nobody holds it any more (the map's own copy is the last) and the job is not open: a lock is
    /// never taken away from a task that holds it or waits for it (review 3, S2). A doomed job's lock is held by `doomed`.
    pub(super) fn prune_locks(&self) {
        let mut locks = self.job_locks.lock().unwrap();
        locks.retain(|id, lock| Arc::strong_count(lock) > 1 || self.usage.counters.job(id).is_some_and(|r| OPEN.contains(&r.state.as_str())));
    }

    /// At the start of the runner: the rows of a conversation that is gone are deleted (its prompt is not kept), its artifacts folder
    /// goes, and the provider forgets a `paid_not_stored` one (review 3). Gone means its record is not found: a record that cannot be read
    /// leaves everything as it is, with one line in the log (review 4, M1).
    pub(crate) async fn forget_orphans(self: &Arc<Self>) {
        let mut ended = Vec::new();
        for session in self.usage.counters.job_sessions() {
            match record(&self.sessions, &session).await {
                Record::Here(_) => continue,
                Record::Unreadable(why) => {
                    tracing::warn!("media jobs: the record of conversation {session} could not be read, its jobs are left as they are: {why}");
                    continue;
                }
                Record::Gone => {}
            }
            for row in self.usage.counters.jobs(Some(&session)) {
                sink_of(self, &row).clear();
                if OPEN.contains(&row.state.as_str()) {
                    // A job that was still open counts as spent, as a cancel does (decision 4): its hold is not left behind.
                    self.usage.counters.job_settle(&row.id, true, self.usage.now_local());
                }
                if row.state == "paid_not_stored" || OPEN.contains(&row.state.as_str()) {
                    ended.push(JobRow { state: if row.state == "paid_not_stored" { row.state.clone() } else { "cancelled".into() }, ..row });
                }
            }
            self.usage.counters.jobs_forget(&session);
            let _ = std::fs::remove_dir_all(self.sessions.artifacts_dir(&session));
        }
        self.clean_later(ended);
    }
}
