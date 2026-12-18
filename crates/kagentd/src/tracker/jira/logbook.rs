//! The logbook (time-tracker.md section 13.2): the ONE caller of the write primitives of a backend. The hub makes it from the backend in use;
//! its entries are called by the owner's log route only (`tracker/worklog/log.rs`, a test reads the sources). An add first looks for the
//! worklog the owner may already have, and looks again after an answer that may have been lost, so a retry or a double click writes once.

use std::sync::Arc;

use tokio::sync::Mutex;

use super::{key_ok, id_ok, Backend, JiraError, Me, NewWorklog, COMMENT_MAX};

/// What one row asks Jira to hold: an issue, a start (unix seconds), a length in seconds and a comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub issue: String,
    pub start: i64,
    pub seconds: i64,
    pub comment: String,
}

/// How a row was done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// A new worklog, with its id.
    Added(String),
    /// The owner's worklog was already there (a retry after a lost answer): its id, and nothing was added.
    Found(String),
    Updated(String),
    /// Deleted, or it was not there any more.
    Deleted,
}

pub struct Logbook {
    backend: Arc<dyn Backend>,
    me: Mutex<Option<Me>>,
}

/// A failure after which the write may still have happened: the answer was lost, or could not be read.
fn may_have_written(e: &JiraError) -> bool {
    matches!(e, JiraError::Unavailable(_) | JiraError::Server(_) | JiraError::Malformed(_))
}

impl Logbook {
    pub(super) fn new(backend: Arc<dyn Backend>) -> Self {
        Self { backend, me: Mutex::new(None) }
    }

    pub fn name(&self) -> &'static str {
        self.backend.name()
    }

    async fn me(&self) -> Result<Me, JiraError> {
        let mut held = self.me.lock().await;
        if let Some(m) = held.clone() {
            return Ok(m);
        }
        let m = self.backend.whoami().await?;
        *held = Some(m.clone());
        Ok(m)
    }

    /// The checks every write makes again, whatever the caller checked.
    fn check(e: &Entry) -> Result<String, JiraError> {
        let key = key_ok(&e.issue)?;
        if !(1..=86_400).contains(&e.seconds) {
            return Err(JiraError::Invalid("a worklog is more than 0 and at most 24 h".into()));
        }
        if e.comment.chars().count() > COMMENT_MAX || e.comment.chars().any(|c| c.is_control() && c != '\n') {
            return Err(JiraError::Invalid(format!("a comment is text of at most {COMMENT_MAX} characters")));
        }
        Ok(key)
    }

    /// The owner's own worklog on the issue with this start and length, when Jira has one.
    async fn find(&self, key: &str, e: &Entry) -> Result<Option<String>, JiraError> {
        let me = self.me().await?;
        let found = self.backend.issue_worklogs(key).await?;
        Ok(found.into_iter().find(|w| w.author == me.id && w.start == e.start && w.seconds == e.seconds).map(|w| w.id))
    }

    /// Log one row: the worklog that is already there is taken, else it is added once.
    pub async fn confirmed_add(&self, e: &Entry) -> Result<Done, JiraError> {
        let key = Self::check(e)?;
        if let Some(id) = self.find(&key, e).await? {
            return Ok(Done::Found(id));
        }
        let w = NewWorklog { start: e.start, seconds: e.seconds, comment: e.comment.clone() };
        match self.backend.add_worklog(&key, &w).await {
            Ok(raw) => Ok(Done::Added(raw.id)),
            Err(err) if may_have_written(&err) => match self.find(&key, e).await {
                Ok(Some(id)) => Ok(Done::Found(id)),
                _ => Err(err),
            },
            Err(err) => Err(err),
        }
    }

    /// The logged worklog `id` takes the row's start, length and comment.
    pub async fn confirmed_update(&self, id: &str, e: &Entry) -> Result<Done, JiraError> {
        let key = Self::check(e)?;
        let id = id_ok(id)?;
        let w = NewWorklog { start: e.start, seconds: e.seconds, comment: e.comment.clone() };
        self.backend.update_worklog(&key, id, &w).await.map(|raw| Done::Updated(raw.id))
    }

    /// The logged worklog `id` is deleted; one that is not there any more counts as deleted.
    pub async fn confirmed_delete(&self, issue: &str, id: &str) -> Result<Done, JiraError> {
        let (key, id) = (key_ok(issue)?, id_ok(id)?);
        match self.backend.delete_worklog(&key, id).await {
            Ok(()) | Err(JiraError::NotFound) => Ok(Done::Deleted),
            Err(e) => Err(e),
        }
    }
}
