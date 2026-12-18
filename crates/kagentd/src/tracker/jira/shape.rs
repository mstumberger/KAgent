//! The answers of Jira as data (time-tracker.md section 12.2): `Cloud` is the shape of `/rest/api/3` (account ids, comments as an Atlassian
//! document), `Server` that of `/rest/api/2` (user names, plain comments). The MCP and acli backends hand over the Cloud shape. A field that
//! is not there is `Malformed`, never a guess.

use serde_json::{json, Value};

use super::{time, Issue, IssueText, JiraError, Me, NewIssue, NewWorklog, Raw, COMMENT_MAX, DESCRIPTION_MAX, STATUS_MAX, SUMMARY_MAX};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Cloud,
    Server,
}

fn bad(what: &str) -> JiraError {
    JiraError::Malformed(what.to_string())
}

fn text(v: &Value, what: &str) -> Result<String, JiraError> {
    v.as_str().map(str::to_string).ok_or_else(|| bad(what))
}

/// A text that is not empty: who the owner is and who wrote a worklog are compared, and two empty ids must never match.
fn id_of(v: &Value, what: &str) -> Result<String, JiraError> {
    text(v, what).and_then(|t| if t.trim().is_empty() { Err(bad(what)) } else { Ok(t) })
}

fn cut(s: String, max: usize) -> String {
    s.chars().take(max).collect()
}

pub fn me(kind: Kind, v: &Value) -> Result<Me, JiraError> {
    let id = match kind {
        Kind::Cloud => id_of(&v["accountId"], "no accountId")?,
        Kind::Server => id_of(&v["name"], "no name").or_else(|_| id_of(&v["key"], "no name"))?,
    };
    Ok(Me { id, name: v["displayName"].as_str().unwrap_or("").to_string(), email: v["emailAddress"].as_str().unwrap_or("").to_string() })
}

pub fn issue(v: &Value) -> Result<Issue, JiraError> {
    Ok(Issue { key: text(&v["key"], "no issue key")?, title: cut(text(&v["fields"]["summary"], "no summary")?, 300), status: v["fields"]["status"]["name"].as_str().unwrap_or("").to_string() })
}

pub fn issues(list: &Value) -> Result<Vec<Issue>, JiraError> {
    list.as_array().ok_or_else(|| bad("no issues list"))?.iter().map(issue).collect()
}

/// Plain text of an Atlassian document (paragraphs on their own lines), or the text itself.
pub fn comment_text(v: &Value) -> String {
    doc_text(v, COMMENT_MAX)
}

/// Plain text of an Atlassian document or of a text, at most `max` characters.
pub fn doc_text(v: &Value, max: usize) -> String {
    fn walk(v: &Value, out: &mut String) {
        match v["type"].as_str() {
            Some("text") => out.push_str(v["text"].as_str().unwrap_or("")),
            Some("hardBreak") => out.push('\n'),
            _ => {
                for c in v["content"].as_array().into_iter().flatten() {
                    walk(c, out);
                }
                match v["type"].as_str() {
                    Some("paragraph") => out.push('\n'),
                    Some("heading" | "listItem") if !out.ends_with('\n') => out.push('\n'),
                    _ => {}
                }
            }
        }
    }
    match v {
        Value::String(s) => cut(s.clone(), max),
        Value::Object(_) => {
            let mut out = String::new();
            walk(v, &mut out);
            cut(out.trim_end().to_string(), max)
        }
        _ => String::new(),
    }
}

/// An issue for the ticket mirror (tickets.md section 16.7): every text cut, a description that is not there is empty.
pub fn issue_text(v: &Value) -> Result<IssueText, JiraError> {
    let key = text(&v["key"], "no issue key")?;
    if super::key_ok(&key).ok().as_deref() != Some(key.as_str()) {
        return Err(bad("the issue key is not a key"));
    }
    let summary = cut(text(&v["fields"]["summary"], "no summary")?, SUMMARY_MAX);
    let status = cut(v["fields"]["status"]["name"].as_str().unwrap_or("").to_string(), STATUS_MAX);
    let labels = v["fields"]["labels"].as_array().into_iter().flatten().filter_map(Value::as_str).take(super::LABELS_MAX).map(|l| cut(l.to_string(), 255)).collect();
    Ok(IssueText { key, summary, status, description: doc_text(&v["fields"]["description"], DESCRIPTION_MAX), labels })
}

/// Server and Data Center render a description as wiki markup (`[~user]` notifies, `!http://x/p.png!` loads an image, `[t|http://x]`
/// links), so the mirror sends it inside one `{noformat}` block: shown as it is, nothing in it is markup. A `{noformat` in the text gets a
/// space after its brace so it cannot close the block. The summary is a plain field in Jira (never rendered as markup): sent as it is.
pub fn plain_block(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut inner = String::with_capacity(text.len() + 16);
    let mut at = 0;
    while let Some(p) = lower[at..].find("{noformat") {
        inner.push_str(&text[at..at + p + 1]);
        inner.push(' ');
        at += p + 1;
    }
    inner.push_str(&text[at..]);
    format!("{{noformat}}\n{inner}\n{{noformat}}")
}

/// The text of a description the mirror sent to Server ([`plain_block`]), without its block; any other text as it is.
pub fn unblock(text: &str) -> String {
    text.strip_prefix("{noformat}\n").and_then(|r| r.strip_suffix("\n{noformat}")).map(str::to_string).unwrap_or_else(|| text.to_string())
}

/// The body of an issue's create (tickets.md section 16.6): Cloud takes the description as an Atlassian document, Server as text.
pub fn issue_body(kind: Kind, i: &NewIssue) -> Value {
    json!({"fields": {"project": {"key": i.project}, "issuetype": {"name": i.issue_type}, "summary": i.summary, "description": description(kind, &i.description), "labels": [i.label]}})
}

/// The body of an issue's update: its summary and description, nothing else.
pub fn update_body(kind: Kind, summary: &str, text: &str) -> Value {
    json!({"fields": {"summary": summary, "description": description(kind, text)}})
}

fn description(kind: Kind, text: &str) -> Value {
    match kind {
        Kind::Cloud => adf(text),
        Kind::Server => Value::String(plain_block(text)),
    }
}

/// The key of a created issue, checked: an answer is untrusted, and the key goes into a path and a link.
pub fn created_key(v: &Value) -> Result<String, JiraError> {
    let key = text(&v["key"], "no key of the new issue")?;
    super::key_ok(&key).ok().filter(|k| *k == key).ok_or_else(|| bad("the new issue's key is not a key"))
}

pub fn adf(text: &str) -> Value {
    let paragraphs: Vec<Value> = text.lines().map(|l| if l.is_empty() { json!({"type": "paragraph"}) } else { json!({"type": "paragraph", "content": [{"type": "text", "text": l}]}) }).collect();
    json!({"type": "doc", "version": 1, "content": paragraphs})
}

pub fn raw(kind: Kind, v: &Value) -> Result<Raw, JiraError> {
    let author = match kind {
        // May be empty (a removed user): it never matches the owner, whose id is never empty (`me`).
        Kind::Cloud => text(&v["author"]["accountId"], "no worklog author")?,
        Kind::Server => text(&v["author"]["name"], "no worklog author").or_else(|_| text(&v["author"]["key"], "no worklog author"))?,
    };
    let id = match &v["id"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return Err(bad("no worklog id")),
    };
    let start = time::parse_started(&text(&v["started"], "no started")?).ok_or_else(|| bad("started is not a time"))?;
    let seconds = v["timeSpentSeconds"].as_i64().ok_or_else(|| bad("no timeSpentSeconds"))?;
    Ok(Raw { id, author, start, seconds, comment: comment_text(&v["comment"]) })
}

/// The body of an add or an update.
pub fn write_body(kind: Kind, zone: &dyn time::Zone, w: &NewWorklog) -> Value {
    let mut body = json!({"started": time::format_started(zone, w.start), "timeSpentSeconds": w.seconds});
    if !w.comment.is_empty() {
        body["comment"] = match kind {
            Kind::Cloud => adf(&w.comment),
            Kind::Server => Value::String(w.comment.clone()),
        };
    }
    body
}

/// The error a program's or a server's words say (acli's stderr, an MCP tool's error text): by the HTTP status or the phrase in it.
/// Never more than a short first line is kept.
pub fn classify(text: &str) -> JiraError {
    let low = text.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if has(&["401", "unauthorized", "not logged in", "not authenticated", "authentication required", "credentials"]) {
        JiraError::Refused
    } else if has(&["403", "forbidden", "permission"]) {
        JiraError::Forbidden
    } else if has(&["404", "not found", "does not exist"]) {
        JiraError::NotFound
    } else if has(&["429", "rate limit", "too many requests"]) {
        let after = low.split("retry after ").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok()).unwrap_or(5);
        JiraError::RateLimited { retry_after: after }
    } else if let Some(code) = ["500", "502", "503", "504"].iter().find(|c| low.contains(*c)) {
        JiraError::Server(code.parse().unwrap_or(500))
    } else {
        JiraError::Unavailable(text.lines().next().unwrap_or("").chars().take(120).collect())
    }
}
