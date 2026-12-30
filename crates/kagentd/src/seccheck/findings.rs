//! Findings and assets (security-checks.md section 8): the id is a hash of target, check and place, so the same run twice updates. Only a
//! check that ran can make a finding `fixed`; `fixed` is never set by hand.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::checks::{NewAsset, Outcome, Report};
use super::evidence::{EvidenceRow, ROLE_PROOF};
use super::store::Store;
use super::{internal, Refusal};
use crate::net::guard::clean;

pub const ACCEPT_MAX_SECS: i64 = 180 * 86_400;
pub const REASON_MAX: usize = 500;
/// Cut of a stored name (a path, a host).
const VALUE_MAX: usize = 300;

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

fn hashed(prefix: &str, parts: [&str; 3]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    format!("{prefix}_{}", h.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect::<String>())
}

fn asset_id(target: &str, kind: &str, value: &str) -> String {
    hashed("a", [target, kind, value])
}

pub fn finding_id(target: &str, check: &str, place: &str) -> String {
    hashed("f", [target, check, place])
}

/// An `until` as the page or a client writes it: `YYYY-MM-DD` (that day's start, UTC) or RFC 3339.
fn until_of(text: &str) -> Option<i64> {
    if let Ok(day) = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return day.and_hms_opt(0, 0, 0).map(|t| t.and_utc().timestamp());
    }
    chrono::DateTime::parse_from_rfc3339(text).ok().map(|t| t.timestamp())
}

impl Store {
    fn asset_seen(&self, target: &str, a: &NewAsset, now: i64) -> rusqlite::Result<()> {
        let parent = a.parent.as_ref().map(|(k, v)| asset_id(target, k, v));
        self.conn().execute(
            "INSERT INTO assets(id,target,kind,value,parent,first_seen,last_seen,in_scope) VALUES(?1,?2,?3,?4,?5,?6,?6,?7)
             ON CONFLICT(id) DO UPDATE SET last_seen=?6, parent=?5, in_scope=?7",
            params![asset_id(target, a.kind, &a.value), target, a.kind, clean::line(&a.value, VALUE_MAX), parent, now, a.in_scope],
        )?;
        Ok(())
    }

    /// Stores what a check saw and returns its outcome: `failed` when its evidence could not be kept. Only a check that `ran` makes
    /// what it did not see `fixed`.
    pub fn apply(&self, target: &str, check: &str, report: &Report, now: i64) -> rusqlite::Result<Outcome> {
        for a in &report.assets {
            self.asset_seen(target, a, now)?;
        }
        let mut outcome = report.outcome.clone();
        let mut seen = Vec::new();
        for f in &report.found {
            let id = finding_id(target, check, &f.place);
            self.conn().execute(
                "INSERT INTO findings(id,target,check_id,severity,title,place,asset,caveat,fix,state,first_seen,last_seen)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,'open',?10,?10)
                 ON CONFLICT(id) DO UPDATE SET severity=?4, title=?5, caveat=?8, fix=?9, last_seen=?10, fixed_at=NULL,
                 state=CASE state WHEN 'fixed' THEN 'open' ELSE state END",
                params![id, target, check, f.severity, f.title, clean::line(&f.place, VALUE_MAX), asset_id(target, f.asset.0, &f.asset.1), f.caveat, f.fix, now],
            )?;
            if let Err(why) = self.put_evidence(&id, ROLE_PROOF, &f.evidence) {
                outcome = Outcome::Failed(why);
            }
            seen.push(id);
        }
        if outcome == Outcome::Ran {
            let c = self.conn();
            let mut st = c.prepare("SELECT id FROM findings WHERE target=?1 AND check_id=?2 AND state<>'fixed'")?;
            let known: Vec<String> = st.query_map(params![target, check], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            for id in known.iter().filter(|id| !seen.contains(id)) {
                c.execute("UPDATE findings SET state='fixed', fixed_at=?2, accepted_reason=NULL, accepted_until=NULL WHERE id=?1", params![id, now])?;
            }
        }
        Ok(outcome)
    }

    /// An acceptance past its date is open again.
    fn expire(&self, now: i64) -> rusqlite::Result<()> {
        self.conn().execute("UPDATE findings SET state='open', accepted_reason=NULL, accepted_until=NULL WHERE state='accepted' AND accepted_until<=?1", [now])?;
        Ok(())
    }

    pub fn findings(&self, target: Option<&str>, state: Option<&str>, now: i64) -> rusqlite::Result<Vec<Finding>> {
        self.expire(now)?;
        let mut all: Vec<Finding> = {
            let c = self.conn();
            let mut st = c.prepare(
                "SELECT id,target,check_id,severity,title,place,asset,caveat,fix,state,accepted_reason,accepted_until,first_seen,last_seen FROM findings
                 WHERE (?1 IS NULL OR target=?1) AND (?2 IS NULL OR state=?2)
                 ORDER BY CASE severity WHEN 'high' THEN 0 WHEN 'medium' THEN 1 WHEN 'low' THEN 2 ELSE 3 END, first_seen, place",
            )?;
            let rows = st.query_map(params![target, state], |r| {
                Ok(Finding {
                    id: r.get(0)?, target: r.get(1)?, check: r.get(2)?, severity: r.get(3)?, title: r.get(4)?, place: r.get(5)?, asset: r.get(6)?,
                    caveat: r.get(7)?, fix: r.get(8)?, state: r.get(9)?, accepted_reason: r.get(10)?, accepted_until: r.get(11)?, first_seen: r.get(12)?, last_seen: r.get(13)?,
                    evidence: Vec::new(),
                })
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for f in &mut all {
            f.evidence = self.evidence_of(&f.id)?;
        }
        Ok(all)
    }

    pub fn assets(&self, target: Option<&str>) -> rusqlite::Result<Vec<Asset>> {
        let c = self.conn();
        let mut st = c.prepare("SELECT id,target,kind,value,parent,first_seen,last_seen,in_scope FROM assets WHERE ?1 IS NULL OR target=?1 ORDER BY target, kind, value")?;
        let rows = st.query_map([target], |r| Ok(Asset { id: r.get(0)?, target: r.get(1)?, kind: r.get(2)?, value: r.get(3)?, parent: r.get(4)?, first_seen: r.get(5)?, last_seen: r.get(6)?, in_scope: r.get(7)? }))?;
        rows.collect()
    }

    fn finding(&self, id: &str, now: i64) -> Result<Finding, Refusal> {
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
