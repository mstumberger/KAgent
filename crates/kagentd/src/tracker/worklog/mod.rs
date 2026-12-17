//! The owner's day files (time-tracker.md section 12.4): `<folder>/<Month>/DATE.json`, `{"date", "rows": [...]}`, in the format the owner's
//! present tools use. Unknown fields of the file and of a row are kept as they are. A save is atomic, refuses a file that changed since it
//! was read, and never changes or drops a logged row (one with a `worklogId`).

pub mod http;
pub mod text;
pub mod view;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_http;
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

impl Row {
    /// Seconds from `start` to `end`; 0 when either is not a time or the end is not after the start.
    pub fn seconds(&self) -> i64 {
        match (clock(&self.start), clock(&self.end)) {
            (Some(s), Some(e)) if e > s => (e - s).num_seconds(),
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
        let (Some(s), Some(e)) = (clock(&r.start), clock(&r.end)) else { return Err(format!("row {n}: start and end are times like 09:30")) };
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
    let was: Vec<&Row> = current.file.rows.iter().filter(|r| r.logged()).collect();
    let now: Vec<&Row> = rows.iter().filter(|r| r.logged()).collect();
    if was.len() != now.len() || !was.iter().all(|w| now.iter().any(|n| n == w)) {
        return Err("a row that is logged in Jira cannot be changed, added or removed here".into());
    }
    if !current.exists && rows.is_empty() {
        return Ok(current);
    }
    let mut file = current.file.clone();
    file.date = date.format("%Y-%m-%d").to_string();
    file.rows = rows;
    let mut text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    text.push('\n');
    let path = locate(folder, date);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("the folder cannot be made: {}", e.kind()))?;
    }
    let tmp = path.with_extension(format!("json.kagent-tmp-{}", std::process::id()));
    let write = || -> std::io::Result<()> {
        std::fs::write(&tmp, text.as_bytes())?;
        if let Ok(meta) = std::fs::metadata(&path) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, &path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("the file cannot be written: {}", e.kind())
    })?;
    Ok(Loaded { version: version_of(text.as_bytes()), file, exists: true })
}
