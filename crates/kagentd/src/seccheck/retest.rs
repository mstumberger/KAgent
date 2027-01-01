//! A retest of one finding (security-checks.md section 20.3; security work): the finding's check on the finding's target, by the run path of
//! every run, kept as a record of its own. Nothing is overwritten, and a retest that could not look never reads as `gone`.

use std::collections::HashMap;
use std::sync::Arc;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use super::checks::{Outcome, Report, Unread};
use super::deep_run::DEEP_AUDIT;
use super::findings::{asset_id, finding_id, Finding};
use super::runs::Started;
use super::store::Store;
use super::{internal, Refusal, SecCheck};
use crate::net::guard::clean;

/// The records kept of one finding; the oldest go.
pub const KEPT: usize = 50;
pub const ROLE_VERIFICATION: &str = "verification";
pub const GONE: &str = "gone";
pub const STILL_THERE: &str = "still_there";
pub const NOT_CHECKED: &str = "not_checked";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Retest {
    pub id: String,
    pub at: i64,
    pub tool_version: String,
    pub check_version: u32,
    pub run: String,
    pub result: String,
    pub reason: String,
}

/// What one run says of one finding, by the rules that also keep it from being fixed (section 8), and the evidence when it was found.
fn verdict<'a>(finding: &Finding, report: &'a Report, outcome: Option<&Outcome>) -> (&'static str, String, Option<&'a str>) {
    let (target, check) = (finding.target.as_str(), finding.check.as_str());
    let found = report.found.iter().find(|f| finding_id(target, check, &f.raw) == finding.id);
    let evidence = found.map(|f| f.evidence.as_str());
    match outcome {
        Some(Outcome::Ran) => {}
        Some(other) => return (NOT_CHECKED, format!("the check was {}: {}", other.word(), other.why().unwrap_or("")), evidence),
        None => return (NOT_CHECKED, "the results of the check could not be stored".into(), evidence),
    }
    if check == DEEP_AUDIT.id {
        let (result, reason) = if found.is_some() { (STILL_THERE, "the same lines are still in the file") } else { (GONE, "the lines this is about are gone or were changed") };
        return (result, reason.into(), evidence);
    }
    if found.is_some() {
        return (STILL_THERE, "the check found it again".into(), evidence);
    }
    let asset = |kind: &str, value: &[u8]| finding.asset.as_deref() == Some(asset_id(target, kind, value).as_str());
    let unread = report.unjudged.iter().any(|raw| finding_id(target, check, raw) == finding.id)
        || report.unread.iter().any(|u| match u {
            Unread::File(path) => asset("file", path),
            Unread::Finding(raw) => finding_id(target, check, raw) == finding.id,
            Unread::Asset(kind, value) => asset(kind, value),
        });
    if unread {
        (NOT_CHECKED, "the check did not read the place this time".into(), None)
    } else {
        (GONE, "the check ran to the end and did not find it".into(), None)
    }
}

impl Store {
    /// Keeps a record and lets go of the ones over `KEPT`, each with its snapshot.
    fn add_retest(&self, finding: &str, r: &Retest, sha256: Option<&str>) -> rusqlite::Result<()> {
        let old: Vec<(String, Option<String>)> = {
            let conn = self.conn();
            let c = conn.unchecked_transaction()?;
            c.execute(
                "INSERT INTO retests(id,finding,at,tool_version,check_version,run,result,reason,sha256) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![r.id, finding, r.at, r.tool_version, r.check_version, r.run, r.result, r.reason, sha256],
            )?;
            c.execute("INSERT INTO retest_totals(finding,total) VALUES(?1,1) ON CONFLICT(finding) DO UPDATE SET total=total+1", [finding])?;
            let old = {
                let mut st = c.prepare("SELECT id,sha256 FROM retests WHERE finding=?1 ORDER BY at DESC, rowid DESC LIMIT -1 OFFSET ?2")?;
                let rows = st.query_map(params![finding, KEPT as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            for (id, _) in &old {
                c.execute("DELETE FROM retests WHERE id=?1", [id])?;
            }
            c.commit()?;
            old
        };
        for sha in old.into_iter().filter_map(|(_, sha)| sha) {
            self.drop_piece(finding, &sha, ROLE_VERIFICATION)?;
        }
        Ok(())
    }
}

/// Puts each finding's records on it, newest first.
pub(super) fn fill(c: &Connection, all: &mut [Finding]) -> rusqlite::Result<()> {
    let mut by: HashMap<String, Vec<Retest>> = HashMap::new();
    let mut st = c.prepare("SELECT finding,id,at,tool_version,check_version,run,result,reason FROM retests ORDER BY at DESC, rowid DESC")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let one = Retest { id: r.get(1)?, at: r.get(2)?, tool_version: r.get(3)?, check_version: r.get(4)?, run: r.get(5)?, result: r.get(6)?, reason: r.get(7)? };
        by.entry(r.get(0)?).or_default().push(one);
    }
    let mut total = c.prepare("SELECT total FROM retest_totals WHERE finding=?1")?;
    for f in all {
        f.retests = by.remove(&f.id).unwrap_or_default();
        f.retests_total = total.query_row([&f.id], |r| r.get(0)).optional()?.unwrap_or(0);
    }
    Ok(())
}

impl SecCheck {
    /// The owner's Retest: refused as a run is (the switch, proof, one run per target), and 202 once the run is under way.
    pub async fn retest(self: &Arc<Self>, finding: &str, who: &str) -> Result<Started, Refusal> {
        let finding = self.store.finding(finding, self.now())?;
        if finding.check == DEEP_AUDIT.id {
            return self.deep_retest(finding, who).await;
        }
        let (target, check) = (finding.target.clone(), finding.check.clone());
        self.start_for(&target, &check, who, Some(finding)).await
    }

    /// The record of a retest whose run has ended, with its snapshot. It blocks.
    pub(super) fn retest_ended(&self, finding: &Finding, check_version: u32, run: &str, report: &Report, outcome: Option<&Outcome>, now: i64) {
        let (result, reason, evidence) = verdict(finding, report, outcome);
        let mut record = Retest {
            id: format!("v_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
            at: now,
            tool_version: env!("CARGO_PKG_VERSION").into(),
            check_version,
            run: run.into(),
            result: result.into(),
            reason: clean::line(&reason, clean::LOG),
        };
        let content = format!("retest {} of {}\nat: {now}\nresult: {result}\n{}\n{}", record.id, finding.id, record.reason, evidence.unwrap_or(""));
        let kept = self.store.put_evidence(&finding.id, ROLE_VERIFICATION, &content);
        let sha = match &kept {
            Ok(sha) => Some(sha.as_str()),
            Err(why) => {
                record.reason = clean::line(&format!("{} (no snapshot: {why})", record.reason), clean::LOG);
                None
            }
        };
        if let Err(e) = self.store.add_retest(&finding.id, &record, sha).map_err(internal) {
            tracing::warn!("security check: a retest could not be recorded: {}", e.message);
        }
    }
}
