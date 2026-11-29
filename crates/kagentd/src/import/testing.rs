//! Fixtures for the tests of the readers and of the core: hand-written files in the shape of each source.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

pub const CLAUDE_OK: &str = include_str!("fixtures/claude_ok.jsonl");
pub const CLAUDE_BROKEN: &str = include_str!("fixtures/claude_broken.jsonl");
const ZCODE_SCHEMA: &str = include_str!("fixtures/zcode_schema.sql");
const ZCODE_ROWS: &str = include_str!("fixtures/zcode_rows.sql");

/// A ZCode database of the shape it has, in `dir`.
pub fn zcode_db(dir: &Path) -> PathBuf {
    let path = dir.join("db.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(ZCODE_SCHEMA).unwrap();
    conn.execute_batch(ZCODE_ROWS).unwrap();
    path
}
