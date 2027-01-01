//! Evidence (security-checks.md section 9): content kept as it was, in a file named by its hash, 0600, read back and compared before its
//! row is stored. A mismatch on a later read is an error, never "no evidence". Secrets are redacted before anything is written.

use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::store::Store;
use super::{internal, Refusal};

pub const PIECE_MAX: usize = 64 * 1024;
pub const TOTAL_MAX: u64 = 200 * 1024 * 1024;
/// Evidence of a finding that has been fixed this long is swept.
pub const FIXED_KEPT_SECS: i64 = 90 * 86_400;
pub const ROLE_PROOF: &str = "proof";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EvidenceRow {
    pub sha256: String,
    pub role: String,
    pub size: i64,
}

/// What all kept pieces hold together.
pub fn evidence_total(c: &Connection) -> rusqlite::Result<u64> {
    c.query_row("SELECT COALESCE(SUM(size),0) FROM (SELECT DISTINCT sha256, size FROM evidence)", [], |r| r.get::<_, i64>(0)).map(|n| n as u64)
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl Store {
    fn evidence_file(&self, sha256: &str) -> PathBuf {
        self.dir.join("evidence").join(&sha256[..2]).join(sha256)
    }

    /// Writes the piece, reads it back, and only then stores the row. `Err` is what makes the check `failed`.
    pub fn put_evidence(&self, finding: &str, role: &str, content: &str) -> Result<String, String> {
        let _files = self.files();
        let c = self.conn();
        let mut total = evidence_total(&c).map_err(|_| "the evidence store cannot be read")?;
        self.write_evidence(&c, &mut total, finding, role, content)
    }

    /// `put_evidence` on the caller's connection, with `files()` held; `total` is what the store holds, read once per run and kept up here.
    pub fn write_evidence(&self, c: &Connection, total: &mut u64, finding: &str, role: &str, content: &str) -> Result<String, String> {
        let content = super::code_patterns::redact_keeping_markers(content);
        let bytes = content.as_bytes();
        if bytes.len() > PIECE_MAX {
            return Err("a piece of evidence is larger than 64 KiB".into());
        }
        let name = sha(bytes);
        let kept: bool = c
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM evidence WHERE sha256=?1)")
            .and_then(|mut st| st.query_row([&name], |r| r.get(0)))
            .map_err(|_| "the evidence store cannot be read")?;
        let added = if kept { 0 } else { bytes.len() as u64 };
        if *total + added > self.total_max {
            return Err("the evidence store is full".into());
        }
        let file = self.evidence_file(&name);
        let written = || -> std::io::Result<Vec<u8>> {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(file.parent().unwrap_or(&self.dir))?;
            // The content is the name: what is there is rewritten, so a damaged piece heals.
            std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&file)?.write_all(bytes)?;
            let mut back = Vec::new();
            std::fs::File::open(&file)?.read_to_end(&mut back)?;
            Ok(back)
        };
        match written() {
            Ok(back) if sha(&back) == name => {}
            Ok(_) => return Err("a piece of evidence did not read back as it was written".into()),
            Err(_) => return Err("the evidence could not be written".into()),
        }
        c.prepare_cached("INSERT OR REPLACE INTO evidence(finding,sha256,role,size) VALUES(?1,?2,?3,?4)")
            .and_then(|mut st| st.execute(params![finding, name, role, bytes.len() as i64]))
            .map_err(|_| "the evidence could not be recorded")?;
        *total += added;
        Ok(name)
    }

    pub fn evidence_of(&self, finding: &str) -> rusqlite::Result<Vec<EvidenceRow>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT sha256,role,size FROM evidence WHERE finding=?1 ORDER BY role, sha256")?;
        let rows = st.query_map([finding], |r| Ok(EvidenceRow { sha256: r.get(0)?, role: r.get(1)?, size: r.get(2)? }))?;
        rows.collect()
    }

    /// A piece of a finding, checked against its hash.
    pub fn evidence(&self, finding: &str, sha256: &str) -> Result<(EvidenceRow, String), Refusal> {
        let row = self
            .conn()
            .query_row("SELECT sha256,role,size FROM evidence WHERE finding=?1 AND sha256=?2", params![finding, sha256], |r| Ok(EvidenceRow { sha256: r.get(0)?, role: r.get(1)?, size: r.get(2)? }))
            .optional()
            .map_err(internal)?
            .ok_or_else(|| Refusal::new("not_found", "this finding has no such evidence"))?;
        let mismatch = || Refusal::new("evidence_mismatch", "the stored evidence is missing or no longer what was kept");
        let mut bytes = Vec::new();
        std::fs::File::open(self.evidence_file(&row.sha256)).and_then(|f| f.take(PIECE_MAX as u64 + 1).read_to_end(&mut bytes)).map_err(|_| mismatch())?;
        if sha(&bytes) != row.sha256 {
            return Err(mismatch());
        }
        let text = String::from_utf8(bytes).map_err(|_| mismatch())?;
        Ok((row, text))
    }

    /// Removes the rows `what` selects, and the files no row names any more.
    fn drop_evidence(&self, what: &str, arg: rusqlite::types::Value) -> rusqlite::Result<()> {
        let _files = self.files();
        let gone: Vec<String> = {
            let c = self.conn();
            let mut st = c.prepare(&format!("SELECT DISTINCT sha256 FROM evidence WHERE {what}"))?;
            let gone = st.query_map([&arg], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            c.execute(&format!("DELETE FROM evidence WHERE {what}"), [&arg])?;
            gone
        };
        for name in gone {
            let used: bool = self.conn().query_row("SELECT EXISTS(SELECT 1 FROM evidence WHERE sha256=?1)", [&name], |r| r.get(0))?;
            if !used {
                let _ = std::fs::remove_file(self.evidence_file(&name));
            }
        }
        Ok(())
    }

    /// Removes one snapshot of a finding, and its file when no other row names it.
    pub(super) fn drop_piece(&self, finding: &str, sha256: &str, role: &str) -> rusqlite::Result<()> {
        let _files = self.files();
        let c = self.conn();
        c.execute("DELETE FROM evidence WHERE finding=?1 AND sha256=?2 AND role=?3", params![finding, sha256, role])?;
        let used: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM evidence WHERE sha256=?1)", [sha256], |r| r.get(0))?;
        if !used {
            let _ = std::fs::remove_file(self.evidence_file(sha256));
        }
        Ok(())
    }

    /// Only what belongs to findings `fixed` for 90 days; evidence of an open or accepted finding stays, and so does the snapshot of a
    /// retest as long as its record is kept (section 20.3).
    pub fn sweep_evidence(&self, now: i64) -> rusqlite::Result<()> {
        let what = "finding IN (SELECT id FROM findings WHERE state='fixed' AND fixed_at < ?1)
            AND NOT EXISTS (SELECT 1 FROM retests r WHERE r.finding=evidence.finding AND r.sha256=evidence.sha256)";
        self.drop_evidence(what, (now - FIXED_KEPT_SECS).into())
    }

    /// The owner removed the target.
    pub fn forget_evidence(&self, target: &str) -> rusqlite::Result<()> {
        self.drop_evidence("finding IN (SELECT id FROM findings WHERE target=?1)", target.to_string().into())
    }
}
