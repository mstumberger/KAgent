//! The reader of ZCode's sessions (import.md section 1): `~/.zcode/cli/db/db.sqlite`. The pure part turns a message and its parts
//! (JSON) into entries; the thin part opens the database read only and reads one session at a time.

use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use super::model::{compact, Entry, Part, Role, Source, Summary};

/// The columns KAgent reads: a database without one of them is a format it does not know.
const NEEDED: [(&str, &[&str]); 3] = [
    ("session", &["id", "directory", "title", "parent_id", "time_created", "time_updated", "time_deleted"]),
    ("message", &["id", "session_id", "time_created", "data"]),
    ("part", &["id", "message_id", "time_created", "data"]),
];

pub fn time_ms(ms: i64) -> Option<DateTime<Utc>> {
    Utc.timestamp_millis_opt(ms).single()
}

/// The entries of one message: `role` from its data, `parts` the data of each part in order. Reasoning, step markers and
/// compaction notes are dropped.
pub fn message_entries(role: &str, at: Option<DateTime<Utc>>, parts: &[Value], sink: &mut dyn FnMut(Entry)) -> usize {
    let role = if role == "user" { Role::User } else { Role::Assistant };
    let mut n = 0;
    let mut emit = |role: Role, part: Part| {
        n += 1;
        sink(Entry { role, part, at });
    };
    for part in parts {
        match part.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = part.get("text").and_then(Value::as_str) {
                    emit(role, Part::Text(t.to_string()));
                }
            }
            Some("tool") => {
                let name = part.get("tool").and_then(Value::as_str).unwrap_or("?").to_string();
                let state = part.get("state").cloned().unwrap_or(Value::Null);
                emit(Role::Assistant, Part::ToolCall { name: name.clone(), input: compact(state.get("input").unwrap_or(&Value::Null)) });
                let status = state.get("status").and_then(Value::as_str).unwrap_or("");
                if let Some(out) = state.get("output").and_then(Value::as_str).filter(|_| matches!(status, "completed" | "error")) {
                    emit(Role::User, Part::ToolResult { name, text: out.to_string(), is_error: status == "error" });
                }
            }
            Some("file") => {
                let mime = part.get("mime").and_then(Value::as_str).unwrap_or("");
                if mime.starts_with("image/") {
                    emit(role, Part::Image);
                } else {
                    emit(role, Part::Text(format!("[file {}]", part.get("filename").and_then(Value::as_str).unwrap_or("?"))));
                }
            }
            _ => {}
        }
    }
    n
}

/// A session row of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct ZSession {
    pub id: String,
    pub directory: String,
    pub title: String,
    pub subagent: bool,
    pub created: i64,
    pub updated: i64,
    pub deleted: bool,
}

pub fn open(path: &Path) -> Result<Connection, String> {
    if !path.is_file() {
        return Err(format!("{} does not exist", path.display()));
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| format!("cannot open the database: {e}"))?;
    conn.busy_timeout(Duration::from_secs(2)).map_err(|e| e.to_string())?;
    for (table, columns) in NEEDED {
        let have: Vec<String> = conn
            .prepare(&format!("pragma table_info({table})"))
            .and_then(|mut s| s.query_map([], |r| r.get::<_, String>(1))?.collect())
            .map_err(|e| failure(&e))?;
        if columns.iter().any(|c| !have.iter().any(|h| h == c)) {
            return Err(super::model::unknown_format(Source::Zcode));
        }
    }
    Ok(conn)
}

/// A locked database is said so; any other error is its text.
pub fn failure(e: &rusqlite::Error) -> String {
    match e {
        rusqlite::Error::SqliteFailure(f, _) if matches!(f.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => "database is locked".into(),
        other => format!("the database could not be read: {other}"),
    }
}

/// The sessions of each folder: `(directory, count, oldest, newest)`, subagents and deleted ones left out.
pub fn by_directory(conn: &Connection) -> Result<Vec<DirectoryRow>, String> {
    let mut stmt = conn
        .prepare("select directory, count(*), min(time_created), max(time_updated) from session where parent_id is null and time_deleted is null group by directory order by max(time_updated) desc")
        .map_err(|e| failure(&e))?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize, r.get(2)?, r.get(3)?))).map_err(|e| failure(&e))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| failure(&e))
}

/// The sessions, the newest first (subagent rows included, marked).
pub fn sessions(conn: &Connection) -> Result<Vec<ZSession>, String> {
    let mut stmt = conn.prepare("select id, directory, title, parent_id, time_created, time_updated, time_deleted from session order by time_updated desc").map_err(|e| failure(&e))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(ZSession { id: r.get(0)?, directory: r.get(1)?, title: r.get(2)?, subagent: r.get::<_, Option<String>>(3)?.is_some(), created: r.get(4)?, updated: r.get(5)?, deleted: r.get::<_, Option<i64>>(6)?.is_some() })
        })
        .map_err(|e| failure(&e))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(|e| failure(&e))
}

/// How many messages a session has (with its update time, the stamp that says it grew).
pub fn message_count(conn: &Connection, id: &str) -> Result<usize, String> {
    conn.query_row("select count(*) from message where session_id = ?1", [id], |r| Ok(r.get::<_, i64>(0)? as usize)).map_err(|e| failure(&e))
}

/// Read one session: its messages in order, each with its parts. A row whose JSON cannot be read is skipped and counted.
pub fn read_session(conn: &Connection, session: &ZSession, sink: &mut dyn FnMut(Entry)) -> Result<Summary, String> {
    let mut summary = Summary { title: Some(session.title.clone()).filter(|t| !t.trim().is_empty()), folder: Some(session.directory.clone()).filter(|d| !d.is_empty()), subagent: session.subagent, recognized: true, ..Summary::default() };
    summary.touch(time_ms(session.created));
    summary.touch(time_ms(session.updated));
    let mut messages = conn.prepare("select id, time_created, data from message where session_id = ?1 order by time_created, id").map_err(|e| failure(&e))?;
    let mut parts = conn.prepare("select data from part where message_id = ?1 order by time_created, id").map_err(|e| failure(&e))?;
    let mut rows = messages.query([&session.id]).map_err(|e| failure(&e))?;
    while let Some(row) = rows.next().map_err(|e| failure(&e))? {
        summary.lines += 1;
        let (id, created, data): (String, i64, String) = match (row.get(0), row.get(1), row.get(2)) {
            (Ok(a), Ok(b), Ok(c)) => (a, b, c),
            _ => {
                summary.bad_lines += 1;
                continue;
            }
        };
        let Ok(message) = serde_json::from_str::<Value>(&data) else {
            summary.bad_lines += 1;
            continue;
        };
        let Some(role) = message.get("role").and_then(Value::as_str) else {
            summary.bad_lines += 1;
            continue;
        };
        let mut list: Vec<Value> = Vec::new();
        let mut part_rows = parts.query([&id]).map_err(|e| failure(&e))?;
        while let Some(p) = part_rows.next().map_err(|e| failure(&e))? {
            match p.get::<_, String>(0).ok().and_then(|d| serde_json::from_str::<Value>(&d).ok()) {
                Some(v) => list.push(v),
                None => summary.bad_lines += 1,
            }
        }
        let at = time_ms(created);
        summary.touch(at);
        summary.entries += message_entries(role, at, &list, sink);
    }
    Ok(summary)
}

/// A directory of sessions: its path, the count, the first and the last time.
pub type DirectoryRow = (String, usize, Option<i64>, Option<i64>);

#[cfg(test)]
mod tests {
    use super::*;

    use crate::import::testing::zcode_db as fixture;

    fn read(conn: &Connection, id: &str) -> (Vec<Entry>, Summary) {
        let session = sessions(conn).unwrap().into_iter().find(|s| s.id == id).unwrap();
        let mut entries = Vec::new();
        let summary = read_session(conn, &session, &mut |e| entries.push(e)).unwrap();
        (entries, summary)
    }

    #[test]
    fn the_sessions_are_listed_and_counted_and_a_subagent_is_marked() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&fixture(dir.path())).unwrap();
        let all = sessions(&conn).unwrap();
        assert_eq!(all.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["ses_2", "ses_sub", "ses_1", "ses_gone"], "the newest first");
        assert_eq!(all.iter().filter(|s| s.subagent).count(), 1);
        assert!(all.iter().find(|s| s.id == "ses_gone").unwrap().deleted);
        assert_eq!(
            by_directory(&conn).unwrap(),
            [("/home/me/code/other".to_string(), 1, Some(1_700_000_600_000), Some(1_700_000_900_000)), ("/home/me/code/parser".to_string(), 1, Some(1_700_000_000_000), Some(1_700_000_500_000))],
            "per folder, the newest first; subagents and deleted ones are not counted"
        );
        assert_eq!(message_count(&conn, "ses_1").unwrap(), 3);
    }

    #[test]
    fn a_session_is_read_with_its_text_tools_files_and_noise() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&fixture(dir.path())).unwrap();
        let (entries, s) = read(&conn, "ses_1");
        assert_eq!(s.title.as_deref(), Some("Port the parser"));
        assert_eq!(s.folder.as_deref(), Some("/home/me/code/parser"));
        assert_eq!(s.bad_lines, 0);
        let parts: Vec<(Role, &Part)> = entries.iter().map(|e| (e.role, &e.part)).collect();
        assert_eq!(parts[0], (Role::User, &Part::Text("Port the parser to Rust".into())));
        assert_eq!(parts[1], (Role::Assistant, &Part::Text("I will start with the lexer.".into())));
        assert_eq!(parts[2], (Role::Assistant, &Part::ToolCall { name: "Bash".into(), input: r#"{"command":"ls src"}"#.into() }));
        assert_eq!(parts[3], (Role::User, &Part::ToolResult { name: "Bash".into(), text: "lexer.rs\nmain.rs".into(), is_error: false }));
        assert_eq!(parts[4], (Role::Assistant, &Part::ToolCall { name: "Edit".into(), input: r#"{"file":"src/lexer.rs"}"#.into() }));
        assert_eq!(parts[5], (Role::User, &Part::ToolResult { name: "Edit".into(), text: "no such file".into(), is_error: true }));
        assert!(parts.contains(&(Role::User, &Part::Image)) && parts.contains(&(Role::User, &Part::Text("[file notes.txt]".into()))));
        assert!(!entries.iter().any(|e| matches!(&e.part, Part::Text(t) if t.contains("reasoning text"))), "reasoning is dropped");
        assert!(!entries.iter().any(|e| matches!(&e.part, Part::ToolResult { name, .. } if name == "Running")), "a call that never finished has no result");
    }

    #[test]
    fn a_row_that_is_not_json_is_skipped_and_counted() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open(&fixture(dir.path())).unwrap();
        let (entries, s) = read(&conn, "ses_2");
        assert_eq!(entries.len(), 1, "the good message");
        assert_eq!(s.bad_lines, 2, "a message that is not JSON, and a part that is not");
    }

    #[test]
    fn a_database_in_another_shape_is_unknown_and_a_missing_file_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("other.sqlite");
        Connection::open(&path).unwrap().execute_batch("create table session (id text primary key, title text); create table message (id text); create table part (id text);").unwrap();
        assert!(open(&path).unwrap_err().contains("does not know yet"));
        assert!(open(&dir.path().join("none.sqlite")).unwrap_err().contains("does not exist"));
    }

    #[test]
    fn a_locked_database_is_reported_as_locked() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(dir.path());
        let writer = Connection::open(&path).unwrap();
        writer.execute_batch("pragma journal_mode = delete; begin exclusive;").unwrap();
        let busy = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        busy.busy_timeout(Duration::from_millis(50)).unwrap();
        let err = by_directory(&busy).unwrap_err();
        assert_eq!(err, "database is locked", "{err}");
        drop(writer);
    }
}
