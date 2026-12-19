//! The Jira backends (time-tracker.md section 12): one contract (`Backend`, the primitives, and `Reader`, what KAgent uses), three
//! implementations (`mcp`, `acli`, `rest`), the one place where local time is handled (`time`). `Reader` has no write; the write primitives
//! of `Backend` have one caller, the `logbook` of the owner's log route (K5, time-tracker.md section 13; a test reads the sources to prove it).
//! Nothing here logs: an error carries words for the owner and never a credential, a header or a response body.

pub mod acli;
pub mod config;
pub mod hub;
pub mod logbook;
pub mod mcp;
pub mod mirror;
pub mod reader;
pub mod rest;
pub mod shape;
pub mod time;

#[cfg(test)]
pub(crate) mod contract;
#[cfg(test)]
mod contract_more;
#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
pub(crate) mod fake_fronts;
#[cfg(test)]
pub(crate) mod fake_http;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_logbook;
#[cfg(test)]
mod tests_mirror;

use std::time::Duration;

use async_trait::async_trait;
use serde::Serialize;

pub use reader::Reader;

/// Who the credential belongs to. `id` is what an author of a worklog is compared with (the account id; on Server the user name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Me {
    pub id: String,
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub key: String,
    pub title: String,
    pub status: String,
}

/// A worklog as a backend reads it: the author is who wrote it (compared with `Me::id`), the start is unix seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raw {
    pub id: String,
    pub author: String,
    pub start: i64,
    pub seconds: i64,
    pub comment: String,
}

/// A worklog of the owner, with its issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worklog {
    pub id: String,
    pub issue: String,
    pub title: String,
    pub start: i64,
    pub seconds: i64,
    pub comment: String,
}

/// What a worklog is made of when it is written (the logbook and the contract tests only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWorklog {
    pub start: i64,
    pub seconds: i64,
    pub comment: String,
}

/// An issue as the ticket mirror reads it (tickets.md section 16.6): untrusted text, cut to [`SUMMARY_MAX`], [`STATUS_MAX`] and
/// [`DESCRIPTION_MAX`] characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueText {
    pub key: String,
    pub summary: String,
    pub status: String,
    pub description: String,
    /// Its labels (at most [`LABELS_MAX`], each cut): the mirror checks that the issue carries the ticket's label before an update.
    pub labels: Vec<String>,
}

/// What a new issue is made of (the ticket mirror and the contract tests only). `label` is the marker that finds it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewIssue {
    pub project: String,
    pub issue_type: String,
    pub summary: String,
    pub description: String,
    pub label: String,
}

pub const SUMMARY_MAX: usize = 300;
pub const STATUS_MAX: usize = 60;
pub const DESCRIPTION_MAX: usize = 4000;
pub const LABELS_MAX: usize = 50;

/// What the MCP and acli backends answer for an issue write: their tool and command names for it are not known (tickets.md 16.6).
pub fn no_issue_writes() -> JiraError {
    JiraError::Unsupported("create or edit an issue (use REST)".into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JiraError {
    Refused,
    Forbidden,
    NotFound,
    RateLimited { retry_after: u64 },
    Server(u16),
    Malformed(String),
    Unavailable(String),
    Unsupported(String),
    Invalid(String),
    NotConfigured,
}

impl JiraError {
    /// The state word the page and the routes use.
    pub fn state(&self) -> &'static str {
        match self {
            Self::Refused => "refused",
            Self::Forbidden => "forbidden",
            Self::NotFound => "notFound",
            Self::RateLimited { .. } => "rateLimited",
            Self::Server(_) => "serverError",
            Self::Malformed(_) => "malformed",
            Self::Unavailable(_) => "unavailable",
            Self::Unsupported(_) => "unsupported",
            Self::Invalid(_) => "invalid",
            Self::NotConfigured => "notConfigured",
        }
    }
}

impl std::fmt::Display for JiraError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused => write!(f, "the credential was refused"),
            Self::Forbidden => write!(f, "Jira says this account may not do that"),
            Self::NotFound => write!(f, "no such issue"),
            Self::RateLimited { retry_after } => write!(f, "Jira asks to wait {retry_after} s"),
            Self::Server(code) => write!(f, "Jira failed ({code})"),
            Self::Malformed(what) => write!(f, "Jira answered with something KAgent cannot read ({what})"),
            Self::Unavailable(why) => write!(f, "cannot reach Jira: {why}"),
            Self::Unsupported(what) => write!(f, "this backend cannot: {what}"),
            Self::Invalid(what) => write!(f, "{what}"),
            Self::NotConfigured => write!(f, "no Jira backend is connected"),
        }
    }
}

impl std::error::Error for JiraError {}

/// The primitives of a backend. Lists are read to their end (up to `limit` for a search).
#[async_trait]
pub trait Backend: Send + Sync {
    fn name(&self) -> &'static str;
    async fn whoami(&self) -> Result<Me, JiraError>;
    async fn issue(&self, key: &str) -> Result<Issue, JiraError>;
    async fn search(&self, jql: &str, limit: usize) -> Result<Vec<Issue>, JiraError>;
    async fn issue_worklogs(&self, key: &str) -> Result<Vec<Raw>, JiraError>;
    // Writes: called by `logbook.rs` (the owner's log route) and the contract tests only.
    async fn add_worklog(&self, issue: &str, w: &NewWorklog) -> Result<Raw, JiraError>;
    async fn update_worklog(&self, issue: &str, id: &str, w: &NewWorklog) -> Result<Raw, JiraError>;
    async fn delete_worklog(&self, issue: &str, id: &str) -> Result<(), JiraError>;
    /// An issue's summary, status and description (tickets.md section 16.6).
    async fn get_issue(&self, key: &str) -> Result<IssueText, JiraError>;
    // Issue writes: called by `mirror.rs` (the owner's mirror routes) and the contract tests only. There is no delete and no transition.
    /// Makes an issue; the answer is its key.
    async fn create_issue(&self, issue: &NewIssue) -> Result<String, JiraError>;
    async fn update_issue(&self, key: &str, summary: &str, description: &str) -> Result<(), JiraError>;
}

/// Time that can be waited for without waiting (a test gives one that records).
#[async_trait]
pub trait Clock: Send + Sync {
    async fn sleep(&self, d: Duration);
}

pub struct RealClock;

#[async_trait]
impl Clock for RealClock {
    async fn sleep(&self, d: Duration) {
        tokio::time::sleep(d).await;
    }
}

/// Most pages read of one list, and the longest wait honoured.
pub const MAX_PAGES: usize = 50;
pub const PAGE: usize = 100;
pub const MAX_WAIT: u64 = 60;
pub const RETRIES: usize = 2;
pub const COMMENT_MAX: usize = 2000;

/// Runs `op`; a 429 is waited for (the wait the answer asked for, at most [`MAX_WAIT`]) and retried at most [`RETRIES`] times. An ask for
/// longer than the cap is returned at once.
pub async fn with_retries<T, F, Fut>(clock: &dyn Clock, mut op: F) -> Result<T, JiraError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, JiraError>>,
{
    let mut waited = 0;
    loop {
        match op().await {
            Err(JiraError::RateLimited { retry_after }) if retry_after <= MAX_WAIT && waited < RETRIES => {
                waited += 1;
                clock.sleep(Duration::from_secs(retry_after)).await;
            }
            other => return other,
        }
    }
}

/// The key as Jira writes it, or `Invalid`: the only text that goes into a path.
pub fn key_ok(key: &str) -> Result<String, JiraError> {
    super::ticket::clean_key(key).ok_or_else(|| JiraError::Invalid(format!("'{}' is not an issue key like KA-31", key.chars().take(40).collect::<String>())))
}

/// A worklog id as a number text, or `Invalid`.
pub fn id_ok(id: &str) -> Result<&str, JiraError> {
    if !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()) {
        Ok(id)
    } else {
        Err(JiraError::Invalid("a worklog id is a number".into()))
    }
}

/// A Jira project key: an upper-case letter, then 1 to 9 upper-case letters or digits.
pub fn project_ok(p: &str) -> Result<&str, JiraError> {
    let b = p.as_bytes();
    if (2..=10).contains(&b.len()) && b[0].is_ascii_uppercase() && b[1..].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        Ok(p)
    } else {
        Err(JiraError::Invalid("a project is a Jira project key like KA".into()))
    }
}

/// A mirror's label: `kagent-`, then lower-case letters, digits and `-` (at most 60): the only text of a label that goes into a JQL.
pub fn label_ok(label: &str) -> Result<&str, JiraError> {
    if label.starts_with("kagent-") && label.len() <= 60 && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        Ok(label)
    } else {
        Err(JiraError::Invalid("a mirror label is kagent- and lower-case letters, digits and -".into()))
    }
}

/// `text` without the characters that end a JQL string.
pub fn jql_text(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '"' | '\\') && !c.is_control()).take(80).collect()
}
