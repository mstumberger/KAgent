//! The media jobs (media.md section 9.2): the table `media_jobs` of `usage.sqlite`, on the ledger's connection and lock. Every change of
//! state is one update that names the state it expects, so a cancel and a finished poll cannot both win. No key is ever in a row.

use rusqlite::{params, Connection, OptionalExtension, Row};

use super::store::Counters;

/// The states a job is still open in: it counts against the limits of 2 per conversation and 4 in all.
pub const OPEN: [&str; 3] = ["submitting", "running", "downloading"];

/// One job as it is kept.
#[derive(Debug, Clone, PartialEq)]
pub struct JobRow {
    pub id: String,
    pub session: String,
    /// `video` or `music`.
    pub kind: String,
    pub provider: String,
    pub model: String,
    /// The provider's id of the job; empty while submitting and for the synchronous fallback.
    pub remote_id: String,
    pub state: String,
    pub spend_id: Option<i64>,
    pub made_id: Option<i64>,
    /// The estimate held, in micro-units of `currency` (empty: free or unpriced).
    pub micro: i64,
    pub currency: String,
    pub unpriced: bool,
    /// 0 open, 1 settled as spent, 2 released.
    pub settled: i64,
    /// The synchronous fallback (decision 8): a restart loses it.
    pub sync: bool,
    pub prompt: String,
    /// JSON: `seconds`, `aspect`, `resolution`, `instrumental`.
    pub params: String,
    pub artifact: Option<String>,
    pub error: Option<String>,
    pub attempts: i64,
    pub polls: i64,
    /// Unix milliseconds of the hub's clock.
    pub next_poll_at: i64,
    pub created_at: i64,
    pub deadline_at: i64,
    pub updated_at: i64,
}

/// What a move of state sets besides the state; `None` keeps the column.
#[derive(Debug, Clone, Default)]
pub struct JobSet {
    pub remote_id: Option<String>,
    pub artifact: Option<String>,
    pub error: Option<String>,
    pub next_poll_at: Option<i64>,
    pub sync: Option<bool>,
    /// Transient errors in a row (the download count of review S1).
    pub attempts: Option<i64>,
}

/// Why a job could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobLimit {
    Conversation(usize),
    All(usize),
    Store,
}

/// The table, and what a restart means for the jobs in it: a `submitting` job, and a synchronous `running` one, are `lost` (settled as
/// spent: their holds are not kept by the sweep that follows in `media_spend::init`).
pub(super) fn init(conn: &Connection, now_ms: i64) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS media_jobs(
           id TEXT PRIMARY KEY, session TEXT NOT NULL, kind TEXT NOT NULL, provider TEXT NOT NULL, model TEXT NOT NULL,
           remote_id TEXT NOT NULL DEFAULT '', state TEXT NOT NULL, spend_id INTEGER, made_id INTEGER, micro INTEGER NOT NULL DEFAULT 0,
           currency TEXT NOT NULL DEFAULT '', unpriced INTEGER NOT NULL DEFAULT 0, settled INTEGER NOT NULL DEFAULT 0, sync INTEGER NOT NULL DEFAULT 0,
           prompt TEXT NOT NULL, params TEXT NOT NULL, artifact TEXT, error TEXT, attempts INTEGER NOT NULL DEFAULT 0, polls INTEGER NOT NULL DEFAULT 0,
           next_poll_at INTEGER NOT NULL, created_at INTEGER NOT NULL, deadline_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
         CREATE INDEX IF NOT EXISTS media_jobs_session ON media_jobs(session);
         CREATE INDEX IF NOT EXISTS media_jobs_state ON media_jobs(state);",
    )?;
    conn.execute(
        "UPDATE media_jobs SET state='lost', settled=CASE WHEN settled=0 THEN 1 ELSE settled END, updated_at=?1,
           error='KAgent stopped while the job was being sent or held; it may have been made, so it counts as spent'
         WHERE state='submitting' OR (state IN ('running','downloading') AND sync=1)",
        params![now_ms],
    )?;
    Ok(())
}

/// The `WHERE` of the sweep of held ledger rows: the hold of a live job is kept.
pub(super) const LIVE_HOLDS: &str = "SELECT spend_id FROM media_jobs WHERE state IN ('running','downloading') AND spend_id IS NOT NULL";

const COLUMNS: &str = "id, session, kind, provider, model, remote_id, state, spend_id, made_id, micro, currency, unpriced, settled, sync, prompt, params, artifact, error, attempts, polls, next_poll_at, created_at, deadline_at, updated_at";

fn row(r: &Row) -> rusqlite::Result<JobRow> {
    Ok(JobRow {
        id: r.get(0)?,
        session: r.get(1)?,
        kind: r.get(2)?,
        provider: r.get(3)?,
        model: r.get(4)?,
        remote_id: r.get(5)?,
        state: r.get(6)?,
        spend_id: r.get(7)?,
        made_id: r.get(8)?,
        micro: r.get(9)?,
        currency: r.get(10)?,
        unpriced: r.get(11)?,
        settled: r.get(12)?,
        sync: r.get(13)?,
        prompt: r.get(14)?,
        params: r.get(15)?,
        artifact: r.get(16)?,
        error: r.get(17)?,
        attempts: r.get(18)?,
        polls: r.get(19)?,
        next_poll_at: r.get(20)?,
        created_at: r.get(21)?,
        deadline_at: r.get(22)?,
        updated_at: r.get(23)?,
    })
}

impl Counters {
    /// Opens `job` as `submitting` if its conversation has fewer than `per_session` open jobs and all have fewer than `all`: the check and
    /// the insert are one transaction, so two calls at once cannot both pass a limit that fits one.
    pub fn job_open(&self, job: &JobRow, per_session: usize, all: usize) -> Result<(), JobLimit> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction().map_err(|_| JobLimit::Store)?;
        let open = |session: Option<&str>| -> usize {
            let q = "SELECT COUNT(*) FROM media_jobs WHERE state IN ('submitting','running','downloading') AND (?1 IS NULL OR session=?1)";
            tx.query_row(q, params![session], |r| r.get::<_, i64>(0)).unwrap_or(i64::MAX) as usize
        };
        if open(Some(&job.session)) >= per_session {
            return Err(JobLimit::Conversation(per_session));
        }
        if open(None) >= all {
            return Err(JobLimit::All(all));
        }
        tx.execute(
            &format!("INSERT INTO media_jobs({COLUMNS}) VALUES(?1,?2,?3,?4,?5,'','submitting',NULL,NULL,0,'',0,0,0,?6,?7,NULL,NULL,0,0,?8,?9,?10,?9)"),
            params![job.id, job.session, job.kind, job.provider, job.model, job.prompt, job.params, job.next_poll_at, job.created_at, job.deadline_at],
        )
        .map_err(|_| JobLimit::Store)?;
        tx.commit().map_err(|_| JobLimit::Store)
    }

    /// The money a job holds: its ledger rows and the estimate.
    pub fn job_hold(&self, id: &str, spend_id: Option<i64>, made_id: Option<i64>, micro: i64, currency: &str, unpriced: bool) {
        let c = self.conn.lock().unwrap();
        let _ = c.execute("UPDATE media_jobs SET spend_id=?2, made_id=?3, micro=?4, currency=?5, unpriced=?6 WHERE id=?1", params![id, spend_id, made_id, micro, currency, unpriced]);
    }

    /// `from` -> `to` with `set`, only if the job is in `from`. Answers whether it moved.
    pub fn job_move(&self, id: &str, from: &str, to: &str, set: &JobSet, now_ms: i64) -> bool {
        let c = self.conn.lock().unwrap();
        c.execute(
            "UPDATE media_jobs SET state=?3, remote_id=COALESCE(?4, remote_id), artifact=COALESCE(?5, artifact), error=COALESCE(?6, error),
               next_poll_at=COALESCE(?7, next_poll_at), sync=COALESCE(?8, sync), updated_at=?9, attempts=COALESCE(?10, attempts) WHERE id=?1 AND state=?2",
            params![id, from, to, set.remote_id, set.artifact, set.error, set.next_poll_at, set.sync, now_ms, set.attempts],
        )
        .map(|n| n == 1)
        .unwrap_or(false)
    }

    /// Marks the job's money settled (`1` spent, `2` released) if it was not: answers whether this call is the one that settles it.
    pub fn job_settle_mark(&self, id: &str, how: i64) -> bool {
        let c = self.conn.lock().unwrap();
        c.execute("UPDATE media_jobs SET settled=?2 WHERE id=?1 AND settled=0", params![id, how]).map(|n| n == 1).unwrap_or(false)
    }

    /// The next poll at `at`, after `polls` polls and `attempts` transient errors.
    pub fn job_poll_later(&self, id: &str, at: i64, polls: i64, attempts: i64) {
        let c = self.conn.lock().unwrap();
        let _ = c.execute("UPDATE media_jobs SET next_poll_at=?2, polls=?3, attempts=?4 WHERE id=?1", params![id, at, polls, attempts]);
    }

    pub fn job(&self, id: &str) -> Option<JobRow> {
        let c = self.conn.lock().unwrap();
        c.query_row(&format!("SELECT {COLUMNS} FROM media_jobs WHERE id=?1"), params![id], row).optional().ok().flatten()
    }

    /// The jobs of `session` (all with `None`), newest first, at most 200.
    pub fn jobs(&self, session: Option<&str>) -> Vec<JobRow> {
        let c = self.conn.lock().unwrap();
        let Ok(mut st) = c.prepare(&format!("SELECT {COLUMNS} FROM media_jobs WHERE ?1 IS NULL OR session=?1 ORDER BY created_at DESC, rowid DESC LIMIT 200")) else { return Vec::new() };
        st.query_map(params![session], row).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// The jobs in one of `states`.
    pub fn jobs_in(&self, states: &[&str]) -> Vec<JobRow> {
        let c = self.conn.lock().unwrap();
        let list = states.iter().map(|s| format!("'{}'", s.replace('\'', ""))).collect::<Vec<_>>().join(",");
        let Ok(mut st) = c.prepare(&format!("SELECT {COLUMNS} FROM media_jobs WHERE state IN ({list}) ORDER BY created_at, rowid")) else { return Vec::new() };
        st.query_map([], row).map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// The rows of a deleted conversation go with it.
    pub fn jobs_forget(&self, session: &str) {
        let c = self.conn.lock().unwrap();
        let _ = c.execute("DELETE FROM media_jobs WHERE session=?1", params![session]);
    }

    /// A job that was refused before it was sent leaves no row.
    pub fn job_drop(&self, id: &str) {
        let c = self.conn.lock().unwrap();
        let _ = c.execute("DELETE FROM media_jobs WHERE id=?1 AND state='submitting'", params![id]);
    }
}
