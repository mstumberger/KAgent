//! The weekly check (docs/specs/health.md section 9): what crossed a threshold. Pure: the facts and the numbers go in, the findings and
//! their words come out. The two collectors the scan does not have (the error lines of the journal, the file systems) are here and in `disk.rs`.

use super::collect::{Ran, Runner};
use super::disk::FileSystem;
use super::model::{CoreEntry, Facts, Probe};

const DAY: i64 = 86_400;

/// The numbers of `settings.health.weekly` that decide what is a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    pub crashes_per_week: u32,
    pub failed_units: u32,
    pub disk_free_percent: u32,
    pub journal_errors_per_day: u32,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self { crashes_per_week: 3, failed_units: 1, disk_free_percent: 10, journal_errors_per_day: 200 }
    }
}

/// One thing over its threshold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// `crash:<program>`, `units`, `disk:<mount>`, `journal`.
    pub id: String,
    pub text: String,
    /// The number the threshold compares (higher is worse): crashes, failed units, error lines, used percent.
    pub value: u64,
}

/// What the run could not read: "journalctl is not installed". Named in the result, never counted as zero.
pub type NotRead = Vec<String>;

/// The error lines of the last 24 hours: the number of non-empty lines of `journalctl -p err --since -1d -o cat`.
pub fn parse_journal_errors(text: &str) -> u64 {
    text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with("-- ")).count() as u64
}

pub const JOURNAL_ERRORS: [&str; 8] = ["journalctl", "-p", "err", "--since", "-1d", "-o", "cat", "-q"];

pub async fn collect_journal_errors(r: &dyn Runner) -> Probe<u64> {
    let cmd = format!("{} --no-pager", JOURNAL_ERRORS.join(" "));
    let mut argv: Vec<&str> = JOURNAL_ERRORS.to_vec();
    argv.push("--no-pager");
    match r.run(&argv).await {
        Ran::Out(o) => Probe::ok(cmd, parse_journal_errors(&o)),
        Ran::Missing(p) => Probe::na(cmd, format!("{p} is not installed")),
        Ran::Failed { text, .. } => Probe::na(cmd, format!("the command failed: {}", text.lines().find(|l| !l.trim().is_empty()).unwrap_or("no output").chars().take(120).collect::<String>())),
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn crash_findings(crashes: &[CoreEntry], now: i64, limit: u32) -> Vec<Finding> {
    let mut by: std::collections::BTreeMap<String, u64> = Default::default();
    for e in crashes.iter().filter(|e| e.time > now - 7 * DAY) {
        *by.entry(e.program()).or_default() += 1;
    }
    let mut over: Vec<(String, u64)> = by.into_iter().filter(|(_, n)| *n >= u64::from(limit)).collect();
    over.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    over.into_iter().map(|(p, n)| Finding { id: format!("crash:{}", super::group::safe_id(&p)), text: format!("{} of {p} in 7 days", plural(n, "crash", "crashes")), value: n }).collect()
}

/// The findings of a run, and what could not be read. A probe that is not available gives no finding and a line in `NotRead`.
pub fn evaluate(facts: &Facts, filesystems: &Probe<Vec<FileSystem>>, journal_errors: &Probe<u64>, t: &Thresholds, now: i64) -> (Vec<Finding>, NotRead) {
    let mut findings = Vec::new();
    let mut not_read = NotRead::new();
    let mut note = |what: &str, why: &Option<String>| not_read.push(format!("{what}: {}", why.as_deref().unwrap_or("not available")));
    match facts.crashes.get() {
        Some(c) => findings.extend(crash_findings(c, now, t.crashes_per_week)),
        None => note("crashes", &facts.crashes.unavailable),
    }
    let units = [&facts.failed_system, &facts.failed_user];
    let counted: Vec<usize> = units.iter().filter_map(|p| p.get().map(Vec::len)).collect();
    if counted.is_empty() {
        note("failed units", &units.iter().find_map(|p| p.unavailable.clone()));
    } else {
        let n = counted.iter().sum::<usize>() as u64;
        if n >= u64::from(t.failed_units) {
            findings.push(Finding { id: "units".into(), text: plural(n, "failed unit", "failed units"), value: n });
        }
    }
    match filesystems.get() {
        Some(list) => {
            for fs in list {
                let free = 100u32.saturating_sub(fs.used_pct);
                if free < t.disk_free_percent {
                    findings.push(Finding { id: format!("disk:{}", fs.mount), text: format!("{} has {free} % free", fs.mount), value: u64::from(fs.used_pct) });
                }
            }
        }
        None => note("disks", &filesystems.unavailable),
    }
    match journal_errors.get() {
        Some(n) if *n >= u64::from(t.journal_errors_per_day) => findings.push(Finding { id: "journal".into(), text: format!("{n} error lines in the journal in 24 hours"), value: *n }),
        Some(_) => {}
        None => note("journal", &journal_errors.unavailable),
    }
    (findings, not_read)
}

/// "Health check: 2 things need a look: a; b" (at most 5 shown).
pub fn notice_text(findings: &[Finding]) -> String {
    format!("Health check: {} {}: {}", things(findings.len()), need(findings.len()), listed(findings))
}

fn need(n: usize) -> &'static str {
    if n == 1 { "needs a look" } else { "need a look" }
}

fn things(n: usize) -> String {
    if n == 1 { "1 thing".into() } else { format!("{n} things") }
}

fn listed(findings: &[Finding]) -> String {
    let shown: Vec<&str> = findings.iter().take(5).map(|f| f.text.as_str()).collect();
    let mut out = shown.join("; ");
    if findings.len() > 5 {
        out.push_str(&format!("; and {} more", findings.len() - 5));
    }
    out
}

/// The result line of the run: what is recorded in the task's history.
pub fn result_line(findings: &[Finding], cleaned: Option<&str>, not_read: &[String]) -> String {
    let mut out = if findings.is_empty() { "nothing to do".to_string() } else { format!("{} {}: {}", things(findings.len()), need(findings.len()), listed(findings)) };
    if let Some(c) = cleaned {
        out.push_str(&format!(". {c}"));
    }
    if !not_read.is_empty() {
        out.push_str(&format!(". Not read: {}", not_read.join("; ")));
    }
    out
}

#[cfg(test)]
#[path = "weekly_tests.rs"]
mod tests;
