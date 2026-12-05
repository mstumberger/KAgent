//! `<data>/scorecard.jsonl` (workflows.md section 18.4): the rows, one JSON object per line. Written by the engine when a run ends and emptied by
//! the owner's Reset: nothing else writes it. The growth sweep never opens it.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use super::row::{backfill_rows_of, rows_of, Row};
use crate::workflow::model::Run;

/// The most rows kept; past it the store drops the oldest (never the sweep).
pub const MAX_ROWS: usize = 20_000;

#[derive(Default)]
struct Inner {
    rows: Vec<Row>,
    /// Rows dropped for the cap since the file began.
    dropped: u64,
    loaded: bool,
}

pub struct Scorecard {
    path: PathBuf,
    max: usize,
    inner: Mutex<Inner>,
}

impl Scorecard {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), max: MAX_ROWS, inner: Mutex::new(Inner::default()) }
    }

    /// As `new`, with a cap of `max` rows (tests).
    pub fn with_cap(path: impl Into<PathBuf>, max: usize) -> Self {
        Self { path: path.into(), max: max.max(1), inner: Mutex::new(Inner::default()) }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// The file is read once, on first use. A line that is not a row is skipped with a warning; the rest is used.
    fn load<'a>(&self, g: &'a mut Inner) -> &'a mut Inner {
        if g.loaded {
            return g;
        }
        g.loaded = true;
        let Ok(text) = std::fs::read_to_string(&self.path) else { return g };
        let mut index: std::collections::HashMap<(String, String, String), usize> = std::collections::HashMap::new();
        for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            if let Some(d) = serde_json::from_str::<serde_json::Value>(line).ok().filter(|v| v.get("dropped").is_some() && v.get("run").is_none()) {
                g.dropped = d["dropped"].as_u64().unwrap_or(0);
                continue;
            }
            match serde_json::from_str::<Row>(line) {
                Ok(row) => {
                    let key = (row.run.clone(), row.task.clone(), row.role.clone());
                    match index.get(&key) {
                        Some(i) => g.rows[*i] = row,
                        None => {
                            index.insert(key, g.rows.len());
                            g.rows.push(row);
                        }
                    }
                }
                Err(e) => tracing::warn!("scorecard line {} is not used: {e}", n + 1),
            }
        }
        g
    }

    /// The rows now, and how many older ones the cap dropped.
    pub fn snapshot(&self) -> (Vec<Row>, u64) {
        let mut g = self.inner.lock().unwrap();
        let g = self.load(&mut g);
        (g.rows.clone(), g.dropped)
    }

    /// Record the rows of a run that ended. A row that is the same as the one kept is not written again; a changed one replaces it.
    pub fn record_run(&self, run: &Run) {
        let new = rows_of(run);
        if new.is_empty() {
            return;
        }
        let mut g = self.inner.lock().unwrap();
        let g = self.load(&mut g);
        let (mut appended, mut replaced) = (Vec::new(), false);
        for row in new {
            match g.rows.iter_mut().find(|r| r.key() == row.key()) {
                Some(old) if *old == row => {}
                Some(old) => {
                    *old = row;
                    replaced = true;
                }
                None => {
                    g.rows.push(row.clone());
                    appended.push(row);
                }
            }
        }
        let over = g.rows.len().saturating_sub(self.max);
        if over > 0 {
            g.rows.drain(..over);
            g.dropped += over as u64;
        }
        let result = if replaced || over > 0 { self.rewrite(g) } else { self.append(&appended) };
        if let Err(e) = result {
            tracing::warn!("the scorecard could not be written: {e}");
        }
    }

    /// Rows for the stored runs that ended and have no row yet (workflows.md section 18.8). A run that already has a row, of any role, is left as
    /// it is, so running it again writes nothing. How many rows were added.
    pub fn backfill(&self, runs: &[Run]) -> usize {
        // Nothing that ended: the file is not even read, so the pass touches nothing and the first use still reads it.
        if !runs.iter().any(|r| r.state.is_final()) {
            return 0;
        }
        let mut g = self.inner.lock().unwrap();
        let g = self.load(&mut g);
        let mut added = Vec::new();
        for run in runs {
            if g.rows.iter().any(|r| r.run == run.id) {
                continue;
            }
            added.extend(backfill_rows_of(run));
        }
        if added.is_empty() {
            return 0;
        }
        g.rows.extend(added.iter().cloned());
        // Old rows sort before the rows of today: the cap drops the oldest by `at`, so the backfill never pushes out a row that was counted live.
        g.rows.sort_by_key(|r| (!r.backfilled, r.at));
        let over = g.rows.len().saturating_sub(self.max);
        if over > 0 {
            g.rows.drain(..over);
            g.dropped += over as u64;
        }
        if let Err(e) = self.rewrite(g) {
            tracing::warn!("the scorecard could not be written: {e}");
        }
        added.len()
    }

    /// The owner's Reset: every row is gone. How many.
    pub fn reset(&self) -> usize {
        let mut g = self.inner.lock().unwrap();
        let g = self.load(&mut g);
        let n = g.rows.len();
        g.rows.clear();
        g.dropped = 0;
        if let Err(e) = std::fs::remove_file(&self.path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("the scorecard could not be removed: {e}");
            }
        }
        n
    }

    fn append(&self, rows: &[Row]) -> std::io::Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut f = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(&self.path)?;
        let mut text = String::new();
        for r in rows {
            text.push_str(&serde_json::to_string(r).map_err(std::io::Error::other)?);
            text.push('\n');
        }
        f.write_all(text.as_bytes())
    }

    fn rewrite(&self, g: &Inner) -> std::io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut text = String::new();
        if g.dropped > 0 {
            text.push_str(&format!("{{\"dropped\":{}}}\n", g.dropped));
        }
        for r in &g.rows {
            text.push_str(&serde_json::to_string(r).map_err(std::io::Error::other)?);
            text.push('\n');
        }
        let tmp = self.path.with_extension(format!("jsonl.tmp{}", std::process::id()));
        {
            let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, &self.path)
    }
}
