//! `<data>/seccheck/seccheck.sqlite` (security-checks.md section 9): 0600 in a folder of 0700. The proof of a target lives here and only
//! here, so a target written into the settings file by hand is unproven.

use std::fs::Permissions;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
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
    /// Held over writing a piece of evidence with its row, and over removing rows and files. Taken before `conn`.
    files: Mutex<()>,
    pub dir: PathBuf,
    /// The most the evidence may hold; a test makes it small.
    pub total_max: u64,
}

impl Store {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        // Also when they are there already: an older file or a restored copy can be open to others.
        std::fs::set_permissions(dir, Permissions::from_mode(0o700))?;
        let file = dir.join("seccheck.sqlite");
        std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&file)?.set_permissions(Permissions::from_mode(0o600))?;
        let conn = Connection::open(&file)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS proofs(target TEXT PRIMARY KEY, kind TEXT NOT NULL, value TEXT NOT NULL, token TEXT NOT NULL,
                last_success INTEGER, how TEXT, problem TEXT);
             CREATE TABLE IF NOT EXISTS runs(id TEXT PRIMARY KEY, target TEXT NOT NULL, at INTEGER NOT NULL, ended INTEGER, state TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS run_checks(run TEXT NOT NULL, check_id TEXT NOT NULL, version INTEGER NOT NULL, outcome TEXT NOT NULL, why TEXT, note TEXT);
             CREATE TABLE IF NOT EXISTS findings(id TEXT PRIMARY KEY, target TEXT NOT NULL, check_id TEXT NOT NULL, severity TEXT NOT NULL, title TEXT NOT NULL,
                place TEXT NOT NULL, asset TEXT, caveat TEXT NOT NULL, fix TEXT NOT NULL, state TEXT NOT NULL, accepted_reason TEXT, accepted_until INTEGER,
                fixed_at INTEGER, first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS assets(id TEXT PRIMARY KEY, target TEXT NOT NULL, kind TEXT NOT NULL, value TEXT NOT NULL, parent TEXT,
                first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL, in_scope INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS evidence(finding TEXT NOT NULL, sha256 TEXT NOT NULL, role TEXT NOT NULL, size INTEGER NOT NULL, PRIMARY KEY(finding, sha256, role));
             CREATE INDEX IF NOT EXISTS evidence_sha ON evidence(sha256);
             CREATE TABLE IF NOT EXISTS retests(id TEXT PRIMARY KEY, finding TEXT NOT NULL, at INTEGER NOT NULL, tool_version TEXT NOT NULL,
                check_version INTEGER NOT NULL, run TEXT NOT NULL, result TEXT NOT NULL, reason TEXT NOT NULL, sha256 TEXT);
             CREATE INDEX IF NOT EXISTS retests_finding ON retests(finding);
             CREATE TABLE IF NOT EXISTS finding_tickets(finding TEXT PRIMARY KEY, ticket TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS retest_totals(finding TEXT PRIMARY KEY, total INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS reviews(finding TEXT PRIMARY KEY, claim TEXT NOT NULL, raw BLOB NOT NULL, lines INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS seal(id INTEGER PRIMARY KEY CHECK(id = 1), sha256 TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS signs(target TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS decoys(target TEXT NOT NULL, path TEXT NOT NULL, PRIMARY KEY(target, path));
             CREATE TABLE IF NOT EXISTS keys(id INTEGER PRIMARY KEY CHECK(id = 1), key BLOB NOT NULL);",
        )?;
        // A store made before runs kept whether they were partial.
        if !conn.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('run_checks') WHERE name='partial')", [], |r| r.get::<_, bool>(0))? {
            conn.execute("ALTER TABLE run_checks ADD COLUMN partial INTEGER NOT NULL DEFAULT 0", [])?;
        }
        // A server listed before its proof existed has no token yet.
        conn.execute("UPDATE proofs SET token=lower(hex(randomblob(16))) WHERE kind='server' AND token=''", [])?;
        Ok(Self { conn: Mutex::new(conn), files: Mutex::new(()), dir: dir.to_path_buf(), total_max: super::evidence::TOTAL_MAX })
    }

    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn files(&self) -> MutexGuard<'_, ()> {
        self.files.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The key of the secret fingerprints (section 16.2): random, made once, kept in this file of 0600. An error when what is
    /// kept is not a key of 32 bytes; it is never replaced by another one.
    pub fn fingerprint_key(&self) -> rusqlite::Result<[u8; 32]> {
        let c = self.conn();
        c.execute("INSERT OR IGNORE INTO keys(id, key) VALUES(1, ?1)", [rand::random::<[u8; 32]>().to_vec()])?;
        c.query_row("SELECT key FROM keys WHERE id=1", [], |r| r.get::<_, [u8; 32]>(0))
    }

    pub fn seal(&self) -> rusqlite::Result<Option<String>> {
        self.conn().query_row("SELECT sha256 FROM seal WHERE id=1", [], |r| r.get(0)).optional()
    }

    pub fn set_seal(&self, sha256: &str) -> rusqlite::Result<()> {
        self.conn().execute("INSERT OR REPLACE INTO seal(id, sha256) VALUES(1, ?1)", [sha256])?;
        Ok(())
    }

    /// Whether this id, kind and value were ever registered.
    pub fn has_proof_row(&self, t: &Target) -> rusqlite::Result<bool> {
        self.conn().query_row("SELECT EXISTS(SELECT 1 FROM proofs WHERE target=?1 AND kind=?2 AND value=?3)", params![t.id, t.kind.word(), t.value], |r| r.get(0))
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

    /// The end of a look: a success moves `last_success`; a failure keeps it and says why. Only the row of this id, kind and value;
    /// returns how many changed (0: it proves nothing).
    pub fn proof_result(&self, t: &Target, outcome: Result<(&str, i64), &str>) -> rusqlite::Result<usize> {
        let of = (&t.id, t.kind.word(), &t.value);
        match outcome {
            Ok((how, at)) => self.conn().execute("UPDATE proofs SET last_success=?4, how=?5, problem=NULL WHERE target=?1 AND kind=?2 AND value=?3", params![of.0, of.1, of.2, at, how]),
            Err(why) => self.conn().execute("UPDATE proofs SET problem=?4 WHERE target=?1 AND kind=?2 AND value=?3", params![of.0, of.1, of.2, why]),
        }
    }

    /// Everything kept about a removed target.
    pub fn forget(&self, target: &str) -> rusqlite::Result<()> {
        self.forget_evidence(target)?;
        let c = self.conn();
        c.execute("DELETE FROM run_checks WHERE run IN (SELECT id FROM runs WHERE target=?1)", [target])?;
        for table in ["retests", "retest_totals", "finding_tickets", "reviews"] {
            c.execute(&format!("DELETE FROM {table} WHERE finding IN (SELECT id FROM findings WHERE target=?1)"), [target])?;
        }
        for table in ["runs", "findings", "assets", "signs", "decoys"] {
            c.execute(&format!("DELETE FROM {table} WHERE target=?1"), [target])?;
        }
        c.execute("DELETE FROM proofs WHERE target=?1", [target])?;
        Ok(())
    }
}
