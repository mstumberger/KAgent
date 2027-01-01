//! Findings and assets (security-checks.md section 8): the id is a hash of target, check and place, so the same run twice updates. Only a
//! check that ran can make a finding `fixed` (of a deep audit only a retest); `fixed` is never set by hand.

use std::collections::HashSet;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::checks::{NewAsset, Outcome, Report, Unread};
use super::deep_run::DEEP_AUDIT;
use super::evidence::{evidence_total, EvidenceRow, ROLE_PROOF};
use super::retest::Retest;
use super::store::Store;
use super::{internal, Refusal};
use crate::net::guard::clean;

pub const ACCEPT_MAX_SECS: i64 = 180 * 86_400;
pub const REASON_MAX: usize = 500;
/// Cut of a stored name (a path, a host).
const VALUE_MAX: usize = 300;
/// Added to the caveat of a finding whose file could not be read; the caveat is written anew when the finding is seen again.
const NOT_READ: &str = " Not read this time: its file is binary or over 1 MiB now.";
/// The same for a part of a server that did not answer.
const NOT_ANSWERED: &str = " Not read this time: the server did not answer this part, or not all of it.";

const FIXED: &str = "UPDATE findings SET state='fixed', fixed_at=?2, accepted_reason=NULL, accepted_until=NULL WHERE id=?1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: String,
    pub target: String,
    pub check: String,
    pub severity: String,
    pub title: String,
    #[serde(rename = "where")]
    pub place: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    pub caveat: String,
    pub fix: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accepted_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accepted_until: Option<i64>,
    pub first_seen: i64,
    pub last_seen: i64,
    pub evidence: Vec<EvidenceRow>,
    /// Of a deep audit: what a model wrote about it, cleaned (section 21.5). Shown as a model's words, never given to another model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim: Option<String>,
    /// The key of the ticket made from it (section 20.2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    /// Newest first, at most `retest::KEPT`; `retests_total` counts also the ones that went.
    pub retests: Vec<Retest>,
    pub retests_total: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub id: String,
    pub target: String,
    pub kind: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub first_seen: i64,
    pub last_seen: i64,
    pub in_scope: bool,
}

fn hashed(prefix: &str, parts: [&[u8]; 3]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
        h.update([0]);
    }
    format!("{prefix}_{}", h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect::<String>())
}

/// The raw bytes of a finding are its path, then what tells it apart behind a NUL (no path holds one).
fn path_of(raw: &[u8]) -> &[u8] {
    raw.split(|b| *b == 0).next().unwrap_or(raw)
}

pub(super) fn asset_id(target: &str, kind: &str, value: &[u8]) -> String {
    hashed("a", [target.as_bytes(), kind.as_bytes(), value])
}

pub fn finding_id(target: &str, check: &str, place: &[u8]) -> String {
    hashed("f", [target.as_bytes(), check.as_bytes(), place])
}

/// An `until` as the page or a client writes it: `YYYY-MM-DD` (that day's start, UTC) or RFC 3339.
fn until_of(text: &str) -> Option<i64> {
    if let Ok(day) = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return day.and_hms_opt(0, 0, 0).map(|t| t.and_utc().timestamp());
    }
    chrono::DateTime::parse_from_rfc3339(text).ok().map(|t| t.timestamp())
}

/// A name as it is stored: a secret inside it is replaced (T-09), then one clean line. The ids hash what was found, not this.
fn shown(name: &str) -> String {
    clean::line(&crate::import::redact::secrets(name), VALUE_MAX)
}

fn asset_seen(c: &Connection, target: &str, a: &NewAsset, now: i64) -> rusqlite::Result<()> {
    let parent = a.parent.as_ref().map(|(k, v)| asset_id(target, k, v.as_bytes()));
    let id = asset_id(target, a.kind, a.raw.as_deref().unwrap_or(a.value.as_bytes()));
    c.prepare_cached(
        "INSERT INTO assets(id,target,kind,value,parent,first_seen,last_seen,in_scope) VALUES(?1,?2,?3,?4,?5,?6,?6,?7)
         ON CONFLICT(id) DO UPDATE SET last_seen=?6, parent=?5, in_scope=?7",
    )?
    .execute(params![id, target, a.kind, shown(&a.value), parent, now, a.in_scope])?;
    Ok(())
}

impl Store {
    /// Stores what a check saw and returns its outcome: `failed` when its evidence could not be kept. Only a check that `ran` makes
    /// what it did not see `fixed`. One transaction: all of a run or nothing of it. It blocks: an async caller uses `spawn_blocking`.
    pub fn apply(&self, target: &str, check: &str, report: &Report, now: i64) -> rusqlite::Result<Outcome> {
        let _files = self.files();
        let conn = self.conn();
        let c = conn.unchecked_transaction()?;
        for a in &report.assets {
            asset_seen(&c, target, a, now)?;
        }
        let mut outcome = report.outcome.clone();
        let mut seen = HashSet::new();
        let mut total = evidence_total(&c)?;
        for f in &report.found {
            let id = finding_id(target, check, &f.raw);
            c.prepare_cached(
                "INSERT INTO findings(id,target,check_id,severity,title,place,asset,caveat,fix,state,first_seen,last_seen)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,'open',?10,?10)
                 ON CONFLICT(id) DO UPDATE SET severity=?4, title=?5, place=?6, caveat=?8, fix=?9, last_seen=?10, fixed_at=NULL,
                 state=CASE state WHEN 'fixed' THEN 'open' ELSE state END",
            )?
            .execute(params![id, target, check, f.severity, f.title, shown(&f.place), asset_id(target, f.asset, path_of(&f.raw)), f.caveat, f.fix, now])?;
            if let Err(why) = self.write_evidence(&c, &mut total, &id, ROLE_PROOF, &f.evidence) {
                outcome = Outcome::Failed(why);
            }
            seen.insert(id);
        }
        for r in &report.reviews {
            c.prepare_cached("INSERT INTO reviews(finding,claim,raw,lines) VALUES(?1,?2,?3,?4) ON CONFLICT(finding) DO UPDATE SET claim=?2")?
                .execute(params![finding_id(target, check, &r.raw), r.claim, r.raw, i64::try_from(r.lines).unwrap_or(0)])?;
        }
        for raw in &report.closed {
            c.execute(FIXED, params![finding_id(target, check, raw), now])?;
        }
        seen.extend(report.unjudged.iter().map(|raw| finding_id(target, check, raw)));
        // A review sees something else each time: what a deep audit did not name again is not gone (section 21.5).
        if outcome == Outcome::Ran && check != DEEP_AUDIT.id {
            let mut st = c.prepare("SELECT id FROM findings WHERE target=?1 AND check_id=?2 AND state<>'fixed'")?;
            let known: Vec<String> = st.query_map(params![target, check], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            let unread = self.unread(&c, target, check, report)?;
            let said = if report.unread.iter().any(|u| matches!(u, Unread::Asset(..))) { NOT_ANSWERED } else { NOT_READ };
            for id in unread.difference(&seen) {
                c.execute("UPDATE findings SET caveat=caveat || ?2 WHERE id=?1 AND instr(caveat, ?2)=0", params![id, said])?;
            }
            for id in known.iter().filter(|id| !seen.contains(*id) && !unread.contains(*id)) {
                c.execute(FIXED, params![id, now])?;
            }
        }
        c.commit()?;
        Ok(outcome)
    }

    /// The findings of this check that are not fixed and that `report` did not look at.
    fn unread(&self, c: &Connection, target: &str, check: &str, report: &Report) -> rusqlite::Result<HashSet<String>> {
        let mut out = HashSet::new();
        for one in &report.unread {
            let (column, id) = match one {
                Unread::File(path) => ("asset", asset_id(target, "file", path)),
                Unread::Finding(raw) => ("id", finding_id(target, check, raw)),
                Unread::Asset(kind, value) => ("asset", asset_id(target, kind, value)),
            };
            let mut st = c.prepare_cached(&format!("SELECT id FROM findings WHERE target=?1 AND check_id=?2 AND state<>'fixed' AND {column}=?3"))?;
            for id in st.query_map(params![target, check, id], |r| r.get(0))? {
                out.insert(id?);
            }
        }
        Ok(out)
    }

    /// An acceptance past its date is open again.
    fn expire(&self, now: i64) -> rusqlite::Result<()> {
        self.conn().execute("UPDATE findings SET state='open', accepted_reason=NULL, accepted_until=NULL WHERE state='accepted' AND accepted_until<=?1", [now])?;
        Ok(())
    }

    pub fn findings(&self, target: Option<&str>, state: Option<&str>, now: i64) -> rusqlite::Result<Vec<Finding>> {
        self.expire(now)?;
        let c = self.conn();
        // One query: a finding's rows are next to each other, one for each piece of its evidence.
        let mut st = c.prepare(
            "SELECT f.id,target,check_id,severity,title,place,asset,caveat,fix,state,accepted_reason,accepted_until,first_seen,last_seen,e.sha256,e.role,e.size,k.ticket,w.claim
             FROM findings f LEFT JOIN evidence e ON e.finding=f.id LEFT JOIN finding_tickets k ON k.finding=f.id LEFT JOIN reviews w ON w.finding=f.id
             WHERE (?1 IS NULL OR target=?1) AND (?2 IS NULL OR state=?2)
             ORDER BY CASE severity WHEN 'high' THEN 0 WHEN 'medium' THEN 1 WHEN 'low' THEN 2 ELSE 3 END, first_seen, place, f.id, e.role, e.sha256",
        )?;
        let mut all: Vec<Finding> = Vec::new();
        let mut rows = st.query(params![target, state])?;
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            if all.last().is_none_or(|f| f.id != id) {
                all.push(Finding {
                    id, target: r.get(1)?, check: r.get(2)?, severity: r.get(3)?, title: r.get(4)?, place: r.get(5)?, asset: r.get(6)?,
                    caveat: r.get(7)?, fix: r.get(8)?, state: r.get(9)?, accepted_reason: r.get(10)?, accepted_until: r.get(11)?, first_seen: r.get(12)?, last_seen: r.get(13)?,
                    evidence: Vec::new(), claim: r.get(18)?, ticket: r.get(17)?, retests: Vec::new(), retests_total: 0,
                });
            }
            if let (Some(sha256), Some(f)) = (r.get::<_, Option<String>>(14)?, all.last_mut()) {
                f.evidence.push(EvidenceRow { sha256, role: r.get(15)?, size: r.get(16)? });
            }
        }
        super::retest::fill(&c, &mut all)?;
        Ok(all)
    }

    pub fn assets(&self, target: Option<&str>) -> rusqlite::Result<Vec<Asset>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT id,target,kind,value,parent,first_seen,last_seen,in_scope FROM assets WHERE ?1 IS NULL OR target=?1 ORDER BY target, kind, value")?;
        let rows = st.query_map([target], |r| Ok(Asset { id: r.get(0)?, target: r.get(1)?, kind: r.get(2)?, value: r.get(3)?, parent: r.get(4)?, first_seen: r.get(5)?, last_seen: r.get(6)?, in_scope: r.get(7)? }))?;
        rows.collect()
    }

    pub(super) fn finding(&self, id: &str, now: i64) -> Result<Finding, Refusal> {
        self.findings(None, None, now).map_err(internal)?.into_iter().find(|f| f.id == id).ok_or_else(|| Refusal::new("not_found", "no finding has this id"))
    }

    /// The owner's decision: `accepted` with a reason and an end date at most 180 days ahead, or `open` again.
    pub fn set_state(&self, id: &str, state: &str, reason: Option<&str>, until: Option<&str>, now: i64) -> Result<Finding, Refusal> {
        let bad = |why: &str| Refusal::new("bad_state", why);
        let current = self.finding(id, now)?;
        if current.state == "fixed" {
            return Err(bad("a fixed finding is changed by a run only"));
        }
        let (reason, until) = match state {
            "open" => (None, None),
            "accepted" => {
                let reason = reason.map(|r| clean::line(r, usize::MAX)).filter(|r| !r.is_empty() && r.chars().count() <= REASON_MAX).ok_or_else(|| bad("give a reason of 1 to 500 characters"))?;
                let until = until.and_then(until_of).filter(|u| *u > now && *u <= now + ACCEPT_MAX_SECS).ok_or_else(|| bad("give an end date, in the future and at most 180 days ahead"))?;
                (Some(reason), Some(until))
            }
            _ => return Err(bad("the state is accepted or open")),
        };
        self.conn().execute("UPDATE findings SET state=?2, accepted_reason=?3, accepted_until=?4 WHERE id=?1", params![id, state, reason, until]).map_err(internal)?;
        self.finding(id, now)
    }

    pub fn has_finding(&self, id: &str) -> rusqlite::Result<bool> {
        Ok(self.conn().query_row("SELECT 1 FROM findings WHERE id=?1", [id], |_| Ok(())).optional()?.is_some())
    }
}
