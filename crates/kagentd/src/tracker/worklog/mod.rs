//! The owner's day files (time-tracker.md section 12.4): `<folder>/<Month>/DATE.json`, `{"date", "rows": [...]}`, in the format the owner's
//! present tools use. Unknown fields of the file and of a row are kept as they are. A save is atomic, refuses a file that changed since it
//! was read, and keeps every logged row (one with a `worklogId`) with its ticket and its id; only the log route writes an id (`set_logged`).

pub mod http;
pub mod log;
pub mod log_http;
pub mod review_http;
pub mod text;
pub mod view;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_http;
#[cfg(test)]
mod tests_log;
#[cfg(test)]
mod tests_log_more;
#[cfg(test)]
mod tests_tool;

use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::jira::COMMENT_MAX;
use super::settings::clock;
use super::ticket::clean_key;

pub const MAX_ROWS: usize = 100;

fn empty_text() -> Value {
    Value::String(String::new())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    #[serde(default)]
    pub start: String,
    #[serde(default)]
    pub end: String,
    #[serde(default)]
    pub issue: String,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub estimated: bool,
    /// Kept as the file has it (the plan does not say whether it is text or a list).
    #[serde(default = "empty_text")]
    pub evidence: Value,
    #[serde(rename = "worklogId", default, skip_serializing_if = "Option::is_none")]
    pub worklog_id: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// The end of a row that ends at midnight (time-tracker.md section 13.3).
pub const END_OF_DAY: &str = "24:00";

/// Minutes since midnight of a start (`HH:MM`) or an end (`HH:MM` or `24:00`).
pub fn minutes(text: &str, end: bool) -> Option<i64> {
    if end && text.trim() == END_OF_DAY {
        return Some(24 * 60);
    }
    clock(text).map(|t| i64::from(chrono::Timelike::num_seconds_from_midnight(&t)) / 60)
}

impl Row {
    /// Wall-clock seconds from `start` to `end` (the planned totals of the day view); 0 when either is not a time or the end is not after
    /// the start. What Jira gets and the cap count is elapsed time (`log::span`).
    pub fn seconds(&self) -> i64 {
        match (minutes(&self.start, false), minutes(&self.end, true)) {
            (Some(s), Some(e)) if e > s => (e - s) * 60,
            _ => 0,
        }
    }

    pub fn logged(&self) -> bool {
        self.worklog_id.as_ref().is_some_and(|v| !v.is_null() && v != "")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayFile {
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub rows: Vec<Row>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A day file as it was read.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub file: DayFile,
    /// A hash of the bytes; `none` when there is no file.
    pub version: String,
    pub exists: bool,
}

pub fn version_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Where the day's file is: `<Month>/DATE.json` when it exists, else `DATE.json` in a folder directly under the folder, else the path
/// a new file gets.
pub fn locate(folder: &Path, date: NaiveDate) -> PathBuf {
    let name = format!("{}.json", date.format("%Y-%m-%d"));
    let standard = folder.join(date.format("%B").to_string()).join(&name);
    if standard.is_file() {
        return standard;
    }
    if let Ok(entries) = std::fs::read_dir(folder) {
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        if let Some(found) = dirs.into_iter().map(|d| d.join(&name)).find(|p| p.is_file()) {
            return found;
        }
    }
    standard
}

pub fn read(folder: &Path, date: NaiveDate) -> Result<Loaded, String> {
    let path = locate(folder, date);
    let text = date.format("%Y-%m-%d").to_string();
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Loaded { file: DayFile { date: text, rows: Vec::new(), extra: Map::new() }, version: "none".into(), exists: false }),
        Err(e) => return Err(format!("{} cannot be read: {}", path.file_name().and_then(|n| n.to_str()).unwrap_or("the file"), e.kind())),
    };
    let mut file: DayFile = serde_json::from_slice(&bytes).map_err(|_| format!("{text}.json is not a day file KAgent can read; it is left as it is"))?;
    if file.date.is_empty() {
        file.date = text;
    }
    Ok(Loaded { file, version: version_of(&bytes), exists: true })
}

/// What a row must be to be saved.
pub fn validate(rows: &[Row]) -> Result<(), String> {
    if rows.len() > MAX_ROWS {
        return Err(format!("at most {MAX_ROWS} rows a day"));
    }
    for (i, r) in rows.iter().enumerate() {
        let n = i + 1;
        if clean_key(&r.issue).is_none() {
            return Err(format!("row {n}: the issue is a ticket key like KA-31"));
        }
        let (Some(s), Some(e)) = (minutes(&r.start, false), minutes(&r.end, true)) else { return Err(format!("row {n}: start and end are times like 09:30")) };
        if e <= s {
            return Err(format!("row {n}: the end is after the start"));
        }
        if r.comment.chars().count() > COMMENT_MAX || r.comment.chars().any(|c| c.is_control() && c != '\n') {
            return Err(format!("row {n}: the comment is text of at most {COMMENT_MAX} characters"));
        }
    }
    Ok(())
}

/// Saves `rows` as the day's rows. `version` is what the page read. Logged rows must be there, unchanged, and no row may claim a worklog
/// id the file did not have.
pub fn save(folder: &Path, date: NaiveDate, version: &str, rows: Vec<Row>) -> Result<Loaded, String> {
    let current = read(folder, date)?;
    if current.version != version {
        return Err("conflict".into());
    }
    let mut rows = rows;
    for r in rows.iter_mut() {
        if let Some(k) = clean_key(&r.issue) {
            r.issue = k;
        }
    }
    validate(&rows)?;
    logged_kept(&current.file.rows, &rows)?;
    if !current.exists && rows.is_empty() {
        return Ok(current);
    }
    let mut file = current.file.clone();
    file.date = date.format("%Y-%m-%d").to_string();
    file.rows = rows;
    write_file(folder, date, file)
}

/// A worklog id as text, whether the file has it as text or as a number.
pub fn id_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The logged rows of the file are all still there, each with its issue and its id (time-tracker.md section 13.5: start, end and comment
/// may change, the row is then "changed since logged"), and no row claims an id the file did not have.
fn logged_kept(was: &[Row], now: &[Row]) -> Result<(), String> {
    let refused = || "a row that is logged in Jira keeps its ticket and its worklog id, and is not removed here (delete it from Jira first)".to_string();
    let ids = |rows: &[Row]| rows.iter().filter(|r| r.logged()).map(|r| (r.worklog_id.as_ref().map(id_text).unwrap_or_default(), r.issue.clone())).collect::<Vec<_>>();
    let (mut a, mut b) = (ids(was), ids(now));
    a.sort();
    b.sort();
    if a != b {
        return Err(refused());
    }
    Ok(())
}

/// The log route's one write to a file (section 13.3): the row at `index` gets `id` as its worklog id, or loses it. `version` is the one the
/// route read or wrote last; the rest of the file stays as it is.
pub fn set_logged(folder: &Path, date: NaiveDate, version: &str, index: usize, id: Option<&str>) -> Result<Loaded, String> {
    let current = read(folder, date)?;
    if current.version != version {
        return Err("conflict".into());
    }
    let mut file = current.file;
    let row = file.rows.get_mut(index).ok_or("the row is not in the file any more")?;
    row.worklog_id = id.map(|i| Value::String(i.to_string()));
    write_file(folder, date, file)
}

fn write_file(folder: &Path, date: NaiveDate, file: DayFile) -> Result<Loaded, String> {
    let mut text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    text.push('\n');
    let path = locate(folder, date);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("the folder cannot be made: {}", e.kind()))?;
    }
    // The rights of the file the owner has stay (a temporary file of its own is made with them).
    let mode = std::fs::metadata(&path).ok().map(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o7777);
    kagent_core::atomic::write_with(&path, text.as_bytes(), kagent_core::atomic::Options { mode, sync: false }).map_err(|e| {
        format!("the file cannot be written: {}", e.kind())
    })?;
    Ok(Loaded { version: version_of(text.as_bytes()), file, exists: true })
}
