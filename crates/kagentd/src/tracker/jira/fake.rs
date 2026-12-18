//! The fake Jira (time-tracker.md section 12.8): one model of issues and worklogs behind three fronts (`fake_http`: REST in both shapes on a
//! loopback port; `fake_fronts`: MCP tool calls and `acli` commands). Every answer body is "from documentation, not recorded".

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::shape;
use super::time::{self, Zone};

pub const ME_CLOUD: &str = "acc-me";
pub const ME_SERVER: &str = "me.name";

#[derive(Clone, Debug)]
pub enum Fault {
    Unauthorized,
    Forbidden,
    Server,
    Malformed,
    RateLimit { after: u64, times: u32 },
    Redirect(String),
}

#[derive(Clone, Debug)]
pub struct FIssue {
    pub key: String,
    pub title: String,
    pub assigned_me: bool,
    pub description: String,
    pub labels: Vec<String>,
    pub status: String,
}

#[derive(Clone, Debug)]
pub struct Fw {
    pub id: u64,
    pub issue: String,
    pub mine: bool,
    pub start: i64,
    pub seconds: i64,
    pub comment: String,
    /// What the client sent as `started`, as text.
    pub sent: String,
}

pub struct Model {
    pub issues: Vec<FIssue>,
    pub worklogs: Vec<Fw>,
    pub next: u64,
    pub fault: Option<Fault>,
    /// The most items of a page the fake gives, whatever the client asked.
    pub page: usize,
    pub requests: Vec<String>,
    pub zone: Arc<dyn Zone>,
    /// The next this many adds are written and then their answer is lost (a timeout, a 504): the client cannot know it was written.
    pub lose_answers: u32,
}

pub type Shared = Arc<Mutex<Model>>;

impl Model {
    pub fn shared(zone: Arc<dyn Zone>, page: usize) -> Shared {
        Arc::new(Mutex::new(Self { issues: Vec::new(), worklogs: Vec::new(), next: 10_000, fault: None, page, requests: Vec::new(), zone, lose_answers: 0 }))
    }

    pub fn add_issue(&mut self, key: &str, title: &str) {
        self.issues.push(FIssue { key: key.into(), title: title.into(), assigned_me: false, description: String::new(), labels: Vec::new(), status: "In Progress".into() });
    }

    pub fn log(&mut self, issue: &str, mine: bool, start: i64, seconds: i64, comment: &str) -> u64 {
        self.next += 1;
        let sent = time::format_started(self.zone.as_ref(), start);
        self.worklogs.push(Fw { id: self.next, issue: issue.into(), mine, start, seconds, comment: comment.into(), sent });
        self.next
    }

    pub fn has_issue(&self, key: &str) -> bool {
        self.issues.iter().any(|i| i.key == key)
    }

    pub fn issue_json(&self, key: &str) -> Option<Value> {
        self.issue_json_of(key, shape::Kind::Cloud)
    }

    /// An issue with its description in the shape of `kind` (an Atlassian document for Cloud, text for Server).
    pub fn issue_json_of(&self, key: &str, kind: shape::Kind) -> Option<Value> {
        self.issues.iter().find(|i| i.key == key).map(|i| {
            let description = match kind {
                shape::Kind::Cloud => shape::adf(&i.description),
                shape::Kind::Server => Value::String(i.description.clone()),
            };
            json!({"key": i.key, "fields": {"summary": i.title, "status": {"name": i.status}, "description": description, "labels": i.labels}})
        })
    }

    /// A create of an issue from a client's body (`fields`): the next key of the project; `None` for a body that is not one.
    pub fn create_issue(&mut self, fields: &Value) -> Option<String> {
        let project = fields["project"]["key"].as_str()?.to_string();
        let summary = fields["summary"].as_str()?.to_string();
        fields["issuetype"]["name"].as_str()?;
        let labels = fields["labels"].as_array().map(|a| a.iter().filter_map(|l| l.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let n = self.issues.iter().filter_map(|i| i.key.strip_prefix(&format!("{project}-")).and_then(|n| n.parse::<u64>().ok())).fold(300, u64::max) + 1;
        let key = format!("{project}-{n}");
        self.issues.push(FIssue { key: key.clone(), title: summary, assigned_me: false, description: shape::doc_text(&fields["description"], 1 << 20), labels, status: "To Do".into() });
        Some(key)
    }

    /// An update of an issue's summary and description from a client's body (`fields`).
    pub fn update_issue(&mut self, key: &str, fields: &Value) -> bool {
        let Some(i) = self.issues.iter_mut().find(|i| i.key == key) else { return false };
        if let Some(s) = fields["summary"].as_str() {
            i.title = s.to_string();
        }
        if !fields["description"].is_null() {
            i.description = shape::doc_text(&fields["description"], 1 << 20);
        }
        true
    }

    /// The issues a JQL of the Reader finds: newest first.
    pub fn search(&self, jql: &str) -> Vec<&FIssue> {
        let quoted = |after: &str| jql.split(after).nth(1).and_then(|r| r.trim_start().strip_prefix('"')).and_then(|r| r.split('"').next()).map(str::to_string);
        let range = quoted("worklogDate >=").zip(quoted("worklogDate <="));
        let (summary, key) = (quoted("summary ~"), quoted("key ="));
        if let Some(label) = quoted("labels =") {
            let project = quoted("project =").map(|p| format!("{p}-"));
            let mut out: Vec<&FIssue> = self.issues.iter().filter(|i| i.labels.contains(&label) && project.as_ref().is_none_or(|p| i.key.starts_with(p.as_str()))).collect();
            out.sort_by(|a, b| a.key.cmp(&b.key));
            return out;
        }
        let mut out: Vec<&FIssue> = self
            .issues
            .iter()
            .rev()
            .filter(|i| {
                let mine: Vec<&Fw> = self.worklogs.iter().filter(|w| w.issue == i.key && w.mine).collect();
                if let Some((a, b)) = &range {
                    return mine.iter().any(|w| {
                        let d = time::local_date(self.zone.as_ref(), w.start).format("%Y-%m-%d").to_string();
                        d >= *a && d <= *b
                    });
                }
                let involved = i.assigned_me || !mine.is_empty();
                let text = match (&summary, &key) {
                    (None, None) => true,
                    (s, k) => s.as_ref().is_some_and(|s| i.title.to_lowercase().contains(&s.to_lowercase())) || k.as_ref().is_some_and(|k| *k == i.key),
                };
                involved && text
            })
            .collect();
        out.truncate(1000);
        out
    }

    pub fn worklog_json(&self, w: &Fw, kind: shape::Kind) -> Value {
        let author = match (kind, w.mine) {
            (shape::Kind::Cloud, true) => json!({"accountId": ME_CLOUD}),
            (shape::Kind::Cloud, false) => json!({"accountId": "acc-other"}),
            (shape::Kind::Server, true) => json!({"name": ME_SERVER}),
            (shape::Kind::Server, false) => json!({"name": "other.name"}),
        };
        let comment = match kind {
            shape::Kind::Cloud => shape::adf(&w.comment),
            shape::Kind::Server => Value::String(w.comment.clone()),
        };
        // Jira writes the start in the zone of the site, with the offset in force then.
        json!({"id": w.id.to_string(), "author": author, "started": time::format_started(self.zone.as_ref(), w.start), "timeSpentSeconds": w.seconds, "comment": comment})
    }

    /// Cloud shape: a search page by token (the offset as text).
    pub fn search_page(&self, jql: &str, token: Option<&str>, kind: shape::Kind, start_at: usize) -> Value {
        let all = self.search(jql);
        let from = match kind {
            shape::Kind::Cloud => token.and_then(|t| t.parse().ok()).unwrap_or(0),
            shape::Kind::Server => start_at,
        };
        let items: Vec<Value> = all.iter().skip(from).take(self.page).filter_map(|i| self.issue_json(&i.key)).collect();
        let next = from + items.len();
        match kind {
            shape::Kind::Cloud if next < all.len() => json!({"issues": items, "nextPageToken": next.to_string(), "isLast": false}),
            shape::Kind::Cloud => json!({"issues": items, "isLast": true}),
            shape::Kind::Server => json!({"startAt": from, "maxResults": self.page, "total": all.len(), "issues": items}),
        }
    }

    pub fn worklog_page(&self, key: &str, start_at: usize, kind: shape::Kind) -> Value {
        let all: Vec<&Fw> = self.worklogs.iter().filter(|w| w.issue == key).collect();
        let items: Vec<Value> = all.iter().skip(start_at).take(self.page).map(|w| self.worklog_json(w, kind)).collect();
        json!({"startAt": start_at, "maxResults": self.page, "total": all.len(), "worklogs": items})
    }

    /// An add or an update from a client: `started` text, seconds, a plain comment.
    pub fn write(&mut self, issue: &str, id: Option<u64>, started: &str, seconds: i64, comment: &str) -> Option<Fw> {
        let start = time::parse_started(started)?;
        match id {
            None => {
                let id = self.log(issue, true, start, seconds, comment);
                let w = self.worklogs.iter_mut().find(|w| w.id == id)?;
                w.sent = started.to_string();
                Some(w.clone())
            }
            Some(id) => {
                let w = self.worklogs.iter_mut().find(|w| w.id == id && w.issue == issue)?;
                (w.start, w.seconds, w.comment, w.sent) = (start, seconds, comment.to_string(), started.to_string());
                Some(w.clone())
            }
        }
    }

    /// True when the answer of the add just written is to be lost.
    pub fn lost(&mut self) -> bool {
        let lose = self.lose_answers > 0;
        self.lose_answers = self.lose_answers.saturating_sub(1);
        lose
    }

    pub fn remove(&mut self, issue: &str, id: u64) -> bool {
        let before = self.worklogs.len();
        self.worklogs.retain(|w| !(w.id == id && w.issue == issue));
        self.worklogs.len() != before
    }
}
