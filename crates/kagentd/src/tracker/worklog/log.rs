//! The owner's log of a day (time-tracker.md section 13.3): the only code that calls the logbook. Every check comes before the first write;
//! then the rows go one by one, and after each success the day file gets the id (or loses it) before the next. A failure stops the rest.

use chrono::NaiveDate;
use kagent_core::audit::{AuditKind, AuditLog};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{id_text, read, set_logged, Row, MAX_ROWS};
use crate::tracker::jira::logbook::{Done, Entry};
use crate::tracker::jira::time::{day_range, local_date, Zone};
use crate::tracker::jira::{JiraError, COMMENT_MAX};
use crate::tracker::settings::clock;
use crate::tracker::ticket::clean_key;
use crate::tracker::Tracker;

/// A row as the owner confirmed it: its place in the file and the values he read.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LogRow {
    pub index: usize,
    pub issue: String,
    pub start: String,
    pub end: String,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub worklog_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LogRequest {
    pub action: String,
    pub version: String,
    pub site: String,
    #[serde(default)]
    pub over_cap: bool,
    /// The day's total in Jira after the call as the confirmation showed it (section 13.3 step 7): a tick over the cap counts only for it.
    #[serde(default)]
    pub seen_total_seconds: Option<i64>,
    pub rows: Vec<LogRow>,
}

/// Why nothing was written; each has its status and code in `log_http.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogError {
    Off,
    Bad(String),
    Busy,
    Conflict,
    Changed(String),
    OverCap(String),
    SiteChanged,
    Jira(JiraError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Log,
    Update,
    Delete,
}

impl Action {
    fn word(self) -> &'static str {
        match self {
            Self::Log => "log",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }
}

/// The instants of a row on its local day: `[start, end)`, or why not. A time in the spring gap is the instant after it, one that happens
/// twice the earlier (`Zone::local_to_utc`).
pub fn span(zone: &dyn Zone, date: NaiveDate, start: &str, end: &str) -> Result<(i64, i64), String> {
    let (_, next) = day_range(zone, date);
    // An end of `24:00` is the next local midnight.
    let e = if end.trim() == super::END_OF_DAY { Some(None) } else { clock(end).map(Some) };
    let (Some(s), Some(e)) = (clock(start), e) else { return Err("start and end are times like 09:30".into()) };
    let (a, b) = (zone.local_to_utc(date.and_time(s)), e.map(|e| zone.local_to_utc(date.and_time(e))).unwrap_or(next));
    if local_date(zone, a) != date || b > next {
        return Err("the row is not inside its day".into());
    }
    if b <= a {
        return Err("the row is empty (or lies in the hour the clock skipped)".into());
    }
    if b - a > 86_400 {
        return Err("a worklog is at most 24 h".into());
    }
    Ok((a, b))
}

fn checked(zone: &dyn Zone, date: NaiveDate, n: usize, r: &LogRow) -> Result<Entry, LogError> {
    let bad = |why: String| LogError::Bad(format!("row {n}: {why}"));
    let key = clean_key(&r.issue).filter(|k| *k == r.issue).ok_or_else(|| bad("the issue is a key like KA-31".into()))?;
    let (a, b) = span(zone, date, &r.start, &r.end).map_err(bad)?;
    if r.comment.chars().count() > COMMENT_MAX || r.comment.chars().any(|c| c.is_control() && c != '\n') {
        return Err(bad(format!("the comment is text of at most {COMMENT_MAX} characters")));
    }
    Ok(Entry { issue: key, start: a, seconds: b - a, comment: r.comment.clone() })
}

/// The stored row is exactly what the owner confirmed.
fn same(stored: &Row, r: &LogRow, action: Action) -> bool {
    let id = stored.worklog_id.as_ref().filter(|_| stored.logged()).map(id_text);
    let ids = match action {
        // A row to log carries no worklog id: one would be taken off the day's sum of the cap (section 13.3 step 3).
        Action::Log => id.is_none() && r.worklog_id.is_none(),
        Action::Update | Action::Delete => id.is_some() && id == r.worklog_id,
    };
    ids && stored.issue == r.issue && stored.start == r.start && stored.end == r.end && stored.comment == r.comment
}

/// Two rows of one request on the same issue may not overlap in time: they would be one worklog in Jira (section 13.3 step 3).
fn overlapping(plan: &[(&LogRow, Entry)]) -> Result<(), LogError> {
    for (i, (ra, a)) in plan.iter().enumerate() {
        for (rb, b) in &plan[i + 1..] {
            if a.issue == b.issue && a.start < b.start + b.seconds && b.start < a.start + a.seconds {
                return Err(LogError::Bad(format!("rows {} and {} overlap on {}: make them one row", ra.index + 1, rb.index + 1, a.issue)));
            }
        }
    }
    Ok(())
}

impl Tracker {
    /// `POST /api/time/day/{date}/log` after the route checked the window's `Origin`. `audit` gets one record per write.
    pub async fn time_log(&self, date: &str, req: LogRequest, audit: Option<&AuditLog>) -> Result<Value, LogError> {
        let cfg = self.config();
        if !cfg.jira.logging {
            return Err(LogError::Off);
        }
        let action = match req.action.as_str() {
            "log" => Action::Log,
            "update" => Action::Update,
            "delete" => Action::Delete,
            _ => return Err(LogError::Bad("action: log, update or delete".into())),
        };
        let day = NaiveDate::parse_from_str(date, "%Y-%m-%d").map_err(|_| LogError::Bad(format!("date: YYYY-MM-DD, not '{date}'")))?;
        let folder = cfg.worklog.path().ok_or_else(|| LogError::Bad("set the work log folder in Settings -> Time tracker -> Jira first".into()))?;
        if req.rows.is_empty() || req.rows.len() > MAX_ROWS {
            return Err(LogError::Bad(format!("1 to {MAX_ROWS} rows")));
        }
        let mut seen: Vec<usize> = req.rows.iter().map(|r| r.index).collect();
        seen.sort_unstable();
        seen.dedup();
        if seen.len() != req.rows.len() {
            return Err(LogError::Bad("a row is named twice".into()));
        }
        let _one = self.log_lock.try_lock().map_err(|_| LogError::Busy)?;
        let loaded = read(&folder, day).map_err(LogError::Bad)?;
        if loaded.version != req.version {
            return Err(LogError::Conflict);
        }
        let hub = self.jira();
        let zone = hub.zone();
        let mut plan = Vec::new();
        for r in &req.rows {
            let n = r.index + 1;
            let stored = loaded.file.rows.get(r.index).ok_or_else(|| LogError::Changed(format!("row {n} is not in the file")))?;
            if !same(stored, r, action) {
                return Err(LogError::Changed(format!("row {n} is not what you confirmed; review the day again")));
            }
            let entry = if action == Action::Delete { Entry { issue: r.issue.clone(), start: 0, seconds: stored.seconds(), comment: String::new() } } else { checked(zone.as_ref(), day, n, r)? };
            plan.push((r, entry));
        }
        if action != Action::Delete {
            overlapping(&plan)?;
        }
        if action != Action::Delete {
            // The cap, checked here (section 13.3 step 7): what Jira holds for the day now, without the worklogs this request updates, plus
            // every row of the request, all as elapsed time.
            let reader = hub.reader(&cfg.jira).await.map_err(LogError::Jira)?;
            let held = reader.worklogs_day_whole(day).await.map_err(LogError::Jira)?;
            let replaced: Vec<&str> = req.rows.iter().filter_map(|r| r.worklog_id.as_deref()).collect();
            let total = held.iter().filter(|w| !replaced.contains(&w.id.as_str())).map(|w| w.seconds).sum::<i64>() + plan.iter().map(|(_, e)| e.seconds).sum::<i64>();
            let cap = i64::from(cfg.jira.day_cap_min) * 60;
            if total > cap && !(req.over_cap && req.seen_total_seconds == Some(total)) {
                let h = |s: i64| s as f64 / 3600.0;
                return Err(LogError::OverCap(if req.over_cap {
                    format!("the day in Jira would hold {:.2} h now, not what the confirmation showed: review the day again", h(total))
                } else {
                    format!("this makes {:.2} h on one day, more than {:.2} h: tick the box to confirm", h(total), h(cap))
                }));
            }
        }
        if hub.site(&cfg.jira).await != req.site {
            return Err(LogError::SiteChanged);
        }
        let book = hub.logbook(&cfg.jira).await.map_err(LogError::Jira)?;
        // The worklogs the day's rows hold: an add never takes one of them for its own (two equal rows, section 13.3).
        let mut taken: Vec<String> = loaded.file.rows.iter().filter(|r| r.logged()).filter_map(|r| r.worklog_id.as_ref().map(id_text)).collect();
        let mut version = loaded.version.clone();
        let mut results = Vec::new();
        let mut stopped = false;
        for (r, e) in &plan {
            if stopped {
                results.push(json!({"index": r.index, "state": "notTried"}));
                continue;
            }
            let id = r.worklog_id.clone().unwrap_or_default();
            let done = match action {
                Action::Log => book.confirmed_add(e, &taken).await,
                Action::Update => book.confirmed_update(&id, e).await,
                Action::Delete => book.confirmed_delete(&r.issue, &id).await,
            };
            let (state, new_id, file_id) = match &done {
                Ok(Done::Added(i)) => ("logged", Some(i.clone()), Some(Some(i.clone()))),
                Ok(Done::Found(i)) => ("found", Some(i.clone()), Some(Some(i.clone()))),
                Ok(Done::Updated(i)) => ("updated", Some(if i.is_empty() { id.clone() } else { i.clone() }), None),
                Ok(Done::Deleted) => ("deleted", None, Some(None)),
                Err(_) => ("failed", None, None),
            };
            if let Some(i) = new_id.clone().filter(|_| action == Action::Log) {
                taken.push(i);
            }
            let mut out = json!({"index": r.index, "state": state});
            if let Some(i) = &new_id {
                out["worklogId"] = json!(i);
            }
            if let Err(err) = &done {
                out["message"] = json!(err.to_string());
                stopped = true;
            } else if let Some(fid) = file_id {
                match set_logged(&folder, day, &version, r.index, fid.as_deref()) {
                    Ok(l) => version = l.version,
                    Err(why) => {
                        out["state"] = json!("failed");
                        out["message"] = json!(format!("in Jira as #{}, but the day file was not updated: {why}", new_id.clone().unwrap_or(id.clone())));
                        stopped = true;
                    }
                }
            }
            if let Some(a) = audit {
                let record = json!({"via": "owner window", "action": action.word(), "issue": r.issue, "date": date, "start": r.start, "seconds": e.seconds, "worklogId": new_id.clone().unwrap_or(id), "result": out["state"], "backend": book.name(), "commentChars": e.comment.chars().count()});
                if let Err(err) = a.append(AuditKind::Worklog, "owner", record) {
                    tracing::warn!("the audit log did not take a worklog record: {err:#}");
                }
            }
            results.push(out);
        }
        self.changed();
        let body = self.time_day(Some(date)).map_err(LogError::Bad)?;
        Ok(json!({"results": results, "day": body}))
    }
}
