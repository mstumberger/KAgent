//! The mirror (tickets.md section 16.6): the ONE caller of the issue writes of a backend. The hub makes it from the backend in use; it is
//! called by the owner's mirror routes only (`tickets/jira/`, a test reads the sources). A create first looks for the issue that carries the
//! ticket's label and looks again after an answer that may have been lost, so a retry or a second click makes one issue. There is no delete
//! and no transition.

use std::sync::Arc;

use super::{key_ok, label_ok, project_ok, Backend, IssueText, JiraError, NewIssue};

/// How a create was done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Made {
    /// A new issue, with its key.
    Created(String),
    /// The issue with the label was already there (a retry after a lost answer, a restart): its key, and nothing was created.
    Found(String),
}

impl Made {
    pub fn key(&self) -> &str {
        match self {
            Self::Created(k) | Self::Found(k) => k,
        }
    }
}

pub struct Mirror {
    backend: Arc<dyn Backend>,
}

/// A failure after which the create may still have happened: the answer was lost, or could not be read.
fn may_have_written(e: &JiraError) -> bool {
    matches!(e, JiraError::Unavailable(_) | JiraError::Server(_) | JiraError::Malformed(_))
}

impl Mirror {
    pub(super) fn new(backend: Arc<dyn Backend>) -> Self {
        Self { backend }
    }

    pub fn name(&self) -> &'static str {
        self.backend.name()
    }

    /// Whether this backend can create and edit an issue (REST only, tickets.md section 16.6).
    pub fn writes(&self) -> bool {
        self.backend.name() == "rest"
    }

    /// The issue now, as text (untrusted, cut).
    pub async fn read(&self, key: &str) -> Result<IssueText, JiraError> {
        self.backend.get_issue(&key_ok(key)?).await
    }

    /// The key of the issue of `project` that carries `label`, when Jira has one (the first by key when there are several). An issue of
    /// another project with the label is never taken.
    pub async fn find_label(&self, project: &str, label: &str) -> Result<Option<String>, JiraError> {
        let (project, label) = (project_ok(project)?, label_ok(label)?);
        let jql = format!("project = \"{project}\" AND labels = \"{label}\" ORDER BY key ASC");
        let prefix = format!("{project}-");
        let mut found: Vec<String> = self.backend.search(&jql, 5).await?.into_iter().map(|i| i.key).filter(|k| k.starts_with(&prefix)).collect();
        found.sort_by_key(|k| super::super::ticket::clean_key(k).and_then(|c| c.split_once('-').and_then(|(_, n)| n.parse::<u64>().ok())).unwrap_or(u64::MAX));
        Ok(found.into_iter().next())
    }

    /// Make the ticket's issue once: the issue with its label is taken when Jira has it, else it is created, and after a failure that may
    /// have written it is looked for once more.
    pub async fn create_once(&self, issue: &NewIssue) -> Result<Made, JiraError> {
        project_ok(&issue.project)?;
        label_ok(&issue.label)?;
        if !self.writes() {
            return Err(super::no_issue_writes());
        }
        if let Some(key) = self.find_label(&issue.project, &issue.label).await? {
            return Ok(Made::Found(key));
        }
        match self.backend.create_issue(issue).await {
            Ok(key) => Ok(Made::Created(key)),
            Err(err) if may_have_written(&err) => match self.find_label(&issue.project, &issue.label).await {
                Ok(Some(key)) => Ok(Made::Found(key)),
                _ => Err(err),
            },
            Err(err) => Err(err),
        }
    }

    /// The issue's summary and description become these; nothing else of the issue changes.
    pub async fn push_issue_text(&self, key: &str, summary: &str, description: &str) -> Result<(), JiraError> {
        let key = key_ok(key)?;
        if !self.writes() {
            return Err(super::no_issue_writes());
        }
        self.backend.update_issue(&key, summary, description).await
    }
}
