//! What KAgent uses of a backend: reads only (time-tracker.md section 12.1). The write primitives of `Backend` are not here, and this type
//! holds the backend where nothing else can reach them.

use std::sync::Arc;

use chrono::{Duration, NaiveDate};
use tokio::sync::Mutex;

use super::time::{self, Zone};
use super::{jql_text, key_ok, Backend, Issue, JiraError, Me, Worklog};

/// A search for a worklog list asks for at most this many issues of a range.
const RANGE_ISSUES: usize = 1000;

pub struct Reader {
    backend: Arc<dyn Backend>,
    zone: Arc<dyn Zone>,
    me: Mutex<Option<Me>>,
}

impl Reader {
    pub fn new(backend: Arc<dyn Backend>, zone: Arc<dyn Zone>) -> Self {
        Self { backend, zone, me: Mutex::new(None) }
    }

    pub fn name(&self) -> &'static str {
        self.backend.name()
    }

    /// Who the credential is. Always asks (the Test button); the answer is kept for the author checks.
    pub async fn whoami(&self) -> Result<Me, JiraError> {
        let me = self.backend.whoami().await?;
        *self.me.lock().await = Some(me.clone());
        Ok(me)
    }

    async fn me(&self) -> Result<Me, JiraError> {
        if let Some(m) = self.me.lock().await.clone() {
            return Ok(m);
        }
        self.whoami().await
    }

    pub async fn issue(&self, key: &str) -> Result<Issue, JiraError> {
        self.backend.issue(&key_ok(key)?).await
    }

    /// The issues the owner is assigned or logged time on, newest first, for the picker.
    pub async fn search_mine(&self, text: &str, limit: usize) -> Result<Vec<Issue>, JiraError> {
        let t = jql_text(text.trim());
        let mut jql = "(assignee = currentUser() OR worklogAuthor = currentUser())".to_string();
        if !t.is_empty() {
            match super::super::ticket::clean_key(&t) {
                Some(key) => jql.push_str(&format!(" AND (key = \"{key}\" OR summary ~ \"{t}\")")),
                None => jql.push_str(&format!(" AND summary ~ \"{t}\"")),
            }
        }
        jql.push_str(" ORDER BY updated DESC");
        self.backend.search(&jql, limit.clamp(1, 50)).await
    }

    pub async fn worklogs_day(&self, date: NaiveDate) -> Result<Vec<Worklog>, JiraError> {
        self.between(date, date).await.map(|(w, _)| w)
    }

    /// The day's worklogs for a sum that must not come out short (the cap of the log route, time-tracker.md section 13.3): a read that hit
    /// the limit of issues is an error, not a smaller sum.
    pub async fn worklogs_day_whole(&self, date: NaiveDate) -> Result<Vec<Worklog>, JiraError> {
        match self.between(date, date).await? {
            (_, true) => Err(JiraError::Invalid(format!("the day has worklogs on {RANGE_ISSUES} issues or more: KAgent cannot count it, so it logs nothing; log this day in Jira"))),
            (w, false) => Ok(w),
        }
    }

    pub async fn worklogs_month(&self, year: i32, month: u32) -> Result<Vec<Worklog>, JiraError> {
        let first = NaiveDate::from_ymd_opt(year, month, 1).ok_or_else(|| JiraError::Invalid("no such month".into()))?;
        let next = if month == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1) } else { NaiveDate::from_ymd_opt(year, month + 1, 1) };
        let last = next.and_then(|n| n.pred_opt()).unwrap_or(first);
        self.between(first, last).await.map(|(w, _)| w)
    }

    /// The owner's worklogs that start on a local day from `first` to `last`. Jira is asked about a day more on each side (its own days
    /// are in the zone of the site), and the answer is cut by the local date.
    /// `true` with them: the search came back with as many issues as it may hold, so there may be more.
    async fn between(&self, first: NaiveDate, last: NaiveDate) -> Result<(Vec<Worklog>, bool), JiraError> {
        let me = self.me().await?;
        let (from, to) = (first - Duration::days(1), last + Duration::days(1));
        let jql = format!("worklogAuthor = currentUser() AND worklogDate >= \"{}\" AND worklogDate <= \"{}\"", from.format("%Y-%m-%d"), to.format("%Y-%m-%d"));
        let (lo, _) = time::day_range(self.zone.as_ref(), first);
        let (_, hi) = time::day_range(self.zone.as_ref(), last);
        let mut out = Vec::new();
        let found = self.backend.search(&jql, RANGE_ISSUES).await?;
        let hit = found.len() >= RANGE_ISSUES;
        for issue in found {
            for w in self.backend.issue_worklogs(&issue.key).await? {
                if w.author == me.id && (lo..hi).contains(&w.start) {
                    out.push(Worklog { id: w.id, issue: issue.key.clone(), title: issue.title.clone(), start: w.start, seconds: w.seconds, comment: w.comment });
                }
            }
        }
        out.sort_by(|a, b| a.start.cmp(&b.start).then(a.id.cmp(&b.id)));
        Ok((out, hit))
    }
}
