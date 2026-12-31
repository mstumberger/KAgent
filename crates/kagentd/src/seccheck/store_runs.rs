//! Runs and the checks of a run (security-checks.md section 7): kept 180 days.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::checks::Outcome;
use super::store::Store;

pub const RUNS_KEPT_SECS: i64 = 180 * 86_400;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunCheck {
    pub check: String,
    pub version: u32,
    /// `running` while the run is open; then `ran`, `skipped` or `failed`.
    pub outcome: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Run {
    pub id: String,
    pub target: String,
    pub at: i64,
    #[serde(rename = "endedAt", skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    pub state: String,
    pub checks: Vec<RunCheck>,
}

impl Store {
    pub fn run_opened(&self, id: &str, target: &str, check: &str, version: u32, at: i64) -> rusqlite::Result<()> {
        let c = self.conn();
        c.execute("INSERT INTO runs(id,target,at,ended,state) VALUES(?1,?2,?3,NULL,'running')", params![id, target, at])?;
        c.execute("INSERT INTO run_checks(run,check_id,version,outcome) VALUES(?1,?2,?3,'running')", params![id, check, version])?;
        Ok(())
    }

    pub fn run_ended(&self, id: &str, state: &str, outcome: &Outcome, note: Option<&str>, at: i64) -> rusqlite::Result<()> {
        let c = self.conn();
        c.execute("UPDATE runs SET state=?2, ended=?3 WHERE id=?1", params![id, state, at])?;
        c.execute("UPDATE run_checks SET outcome=?2, why=?3, note=?4 WHERE run=?1", params![id, outcome.word(), outcome.why(), note])?;
        Ok(())
    }

    /// The run did not look at everything (`Report::partial`): kept before the run shows as ended.
    pub fn run_partial(&self, id: &str) -> rusqlite::Result<()> {
        self.conn().execute("UPDATE run_checks SET partial=1 WHERE run=?1", [id])?;
        Ok(())
    }

    /// A run that was open when the daemon stopped has failed; nothing runs at open.
    pub fn close_open_runs(&self, at: i64) -> rusqlite::Result<()> {
        let c = self.conn();
        c.execute("UPDATE run_checks SET outcome='failed', why='the daemon stopped' WHERE outcome='running'", [])?;
        c.execute("UPDATE runs SET state='failed', ended=?1 WHERE state='running'", [at])?;
        Ok(())
    }

    pub fn run(&self, id: &str) -> rusqlite::Result<Option<Run>> {
        let c = self.conn();
        let Some(mut run) = c
            .query_row("SELECT id,target,at,ended,state FROM runs WHERE id=?1", [id], |r| Ok(Run { id: r.get(0)?, target: r.get(1)?, at: r.get(2)?, ended_at: r.get(3)?, state: r.get(4)?, checks: Vec::new() }))
            .optional()?
        else {
            return Ok(None);
        };
        let mut st = c.prepare("SELECT check_id,version,outcome,why,note FROM run_checks WHERE run=?1 ORDER BY rowid")?;
        run.checks = st.query_map([id], |r| Ok(RunCheck { check: r.get(0)?, version: r.get(1)?, outcome: r.get(2)?, why: r.get(3)?, note: r.get(4)? }))?.collect::<rusqlite::Result<_>>()?;
        Ok(Some(run))
    }

    /// The latest run of a target.
    pub fn last_run(&self, target: &str) -> rusqlite::Result<Option<Run>> {
        let id: Option<String> = self.conn().query_row("SELECT id FROM runs WHERE target=?1 ORDER BY at DESC, rowid DESC LIMIT 1", [target], |r| r.get(0)).optional()?;
        id.map_or(Ok(None), |id| self.run(&id))
    }

    /// The latest run of one check of a target.
    pub fn last_run_of(&self, target: &str, check: &str) -> rusqlite::Result<Option<Run>> {
        let sql = "SELECT r.id FROM runs r JOIN run_checks c ON c.run=r.id WHERE r.target=?1 AND c.check_id=?2 ORDER BY r.at DESC, r.rowid DESC LIMIT 1";
        let id: Option<String> = self.conn().query_row(sql, [target, check], |r| r.get(0)).optional()?;
        id.map_or(Ok(None), |id| self.run(&id))
    }

    /// The outcome of the latest run of one check of a target.
    pub fn last_outcome(&self, target: &str, check: &str) -> rusqlite::Result<Option<String>> {
        let sql = "SELECT c.outcome FROM runs r JOIN run_checks c ON c.run=r.id WHERE r.target=?1 AND c.check_id=?2 ORDER BY r.at DESC, r.rowid DESC LIMIT 1";
        self.conn().query_row(sql, [target, check], |r| r.get(0)).optional()
    }

    /// The outcome and the time of the latest run of one check of a target, and whether it left something out.
    pub fn last_of(&self, target: &str, check: &str) -> rusqlite::Result<Option<(String, i64, bool)>> {
        let sql = "SELECT c.outcome, r.at, c.partial FROM runs r JOIN run_checks c ON c.run=r.id WHERE r.target=?1 AND c.check_id=?2 ORDER BY r.at DESC, r.rowid DESC LIMIT 1";
        self.conn().query_row(sql, [target, check], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()
    }

    /// The note of the latest run of one check of a target.
    pub fn last_note(&self, target: &str, check: &str) -> rusqlite::Result<Option<String>> {
        let sql = "SELECT c.note FROM runs r JOIN run_checks c ON c.run=r.id WHERE r.target=?1 AND c.check_id=?2 ORDER BY r.at DESC, r.rowid DESC LIMIT 1";
        Ok(self.conn().query_row(sql, [target, check], |r| r.get::<_, Option<String>>(0)).optional()?.flatten())
    }

    /// Whether any run of a check of the table ran to the end on the target; a model's review is not one (section 21).
    pub fn has_complete_run(&self, target: &str) -> rusqlite::Result<bool> {
        self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM runs r JOIN run_checks c ON c.run=r.id WHERE r.target=?1 AND c.outcome='ran' AND c.check_id NOT IN ('proof', 'deep-audit', 'deep-audit-retest'))",
            [target],
            |r| r.get(0),
        )
    }

    pub fn prune_runs(&self, now: i64) -> rusqlite::Result<()> {
        let c = self.conn();
        c.execute("DELETE FROM run_checks WHERE run IN (SELECT id FROM runs WHERE at < ?1 AND state<>'running')", [now - RUNS_KEPT_SECS])?;
        c.execute("DELETE FROM runs WHERE at < ?1 AND state<>'running'", [now - RUNS_KEPT_SECS])?;
        Ok(())
    }
}
