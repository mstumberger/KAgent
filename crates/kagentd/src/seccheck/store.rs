//! `<data>/seccheck/seccheck.sqlite` (security-checks.md section 9): 0600 in a folder of 0700. The proof of a target lives here and only
//! here, so a target written into the settings file by hand is unproven.

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use rusqlite::{params, Connection, OptionalExtension};

use super::settings::Target;

/// A proof lapses this long after the last success (T-02).
pub const LAPSE_SECS: i64 = 30 * 86_400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    pub token: String,
    pub last_success: Option<i64>,
    pub how: Option<String>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProofState {
    Unproven,
    Proven,
    Lapsed,
}

impl ProofState {
    pub fn word(self) -> &'static str {
        match self {
            Self::Unproven => "unproven",
            Self::Proven => "proven",
            Self::Lapsed => "lapsed",
        }
    }
}

impl Proof {
    pub fn state(&self, now: i64) -> ProofState {
        match self.last_success {
            None => ProofState::Unproven,
            Some(at) if now - at > LAPSE_SECS => ProofState::Lapsed,
            Some(_) => ProofState::Proven,
        }
    }
}

pub struct Store {
    conn: Mutex<Connection>,
    pub dir: PathBuf,
}

impl Store {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let file = dir.join("seccheck.sqlite");
        std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&file)?;
        let conn = Connection::open(&file)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS proofs(target TEXT PRIMARY KEY, kind TEXT NOT NULL, value TEXT NOT NULL, token TEXT NOT NULL,
                last_success INTEGER, how TEXT, problem TEXT);
        )?;
        Ok(Self { conn: Mutex::new(conn), dir: dir.to_path_buf() })
    }

    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new target's proof row; `proven_at` for a repository, which its registration proves.
    pub fn register(&self, t: &Target, token: &str, proven_at: Option<i64>) -> rusqlite::Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO proofs(target,kind,value,token,last_success,how,problem) VALUES(?1,?2,?3,?4,?5,?6,NULL)",
            params![t.id, t.kind.word(), t.value, token, proven_at, proven_at.map(|_| "registered")],
        )?;
        Ok(())
    }

    /// The proof of this target with this very value; a row of another value proves nothing.
    pub fn proof(&self, t: &Target) -> rusqlite::Result<Proof> {
        let row = self
            .conn()
            .query_row(
                "SELECT token,last_success,how,problem FROM proofs WHERE target=?1 AND kind=?2 AND value=?3",
                params![t.id, t.kind.word(), t.value],
                |r| Ok(Proof { token: r.get(0)?, last_success: r.get(1)?, how: r.get(2)?, problem: r.get(3)? }),
            )
            .optional()?;
        Ok(row.unwrap_or(Proof { token: String::new(), last_success: None, how: None, problem: None }))
    }

    /// The end of a look: a success moves `last_success`; a failure keeps it and says why.
    pub fn proof_result(&self, target: &str, outcome: Result<(&str, i64), &str>) -> rusqlite::Result<()> {
        match outcome {
            Ok((how, at)) => self.conn().execute("UPDATE proofs SET last_success=?2, how=?3, problem=NULL WHERE target=?1", params![target, at, how])?,
            Err(why) => self.conn().execute("UPDATE proofs SET problem=?2 WHERE target=?1", params![target, why])?,
        };
        Ok(())
    }

    /// Everything kept about a removed target.
    pub fn forget(&self, target: &str) -> rusqlite::Result<()> {
        self.conn().execute("DELETE FROM proofs WHERE target=?1", [target])?;
        Ok(())
    }
}
