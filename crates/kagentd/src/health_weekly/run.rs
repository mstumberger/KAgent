//! One weekly check (health.md section 9.3): the collectors, the findings, the cleaning of KAgent's own temp files. No model, no fix.
//! It imports none of the fix modules of the health module: `tests::the_run_has_no_way_to_apply_a_fix` reads the sources of this folder.

use std::path::{Path, PathBuf};

use kagent_core::health::collect::{Runner, ALL_AREAS};
use kagent_core::health::model::Env;
use kagent_core::health::weekly::{self, Finding};
use kagent_core::health::{disk, history, own_temp};

use super::settings::WeeklySection;

/// What a run needs, all of it injected so a test runs on fakes.
pub struct Parts<'a> {
    pub runner: &'a dyn Runner,
    pub env: &'a Env,
    pub cfg: &'a WeeklySection,
    /// `<data>/ocr/tmp`.
    pub ocr_tmp: Option<&'a Path>,
    /// Keep the scan as the last report of the Health tab.
    pub remember: bool,
    /// `<data>/health-weekly-history.json`: the run is added to it (health.md section 9.7).
    pub history: Option<&'a Path>,
}

pub struct Checked {
    pub findings: Vec<Finding>,
    /// The result line of the run.
    pub line: String,
}

pub async fn run_check(p: &Parts<'_>) -> Checked {
    let (report, facts) = kagent_core::health::scan_with(p.runner, p.env, ALL_AREAS).await;
    if p.remember {
        kagent_core::health::remember(&report);
    }
    let filesystems = disk::collect_filesystems(p.runner).await;
    let errors = weekly::collect_journal_errors(p.runner).await;
    let (findings, not_read) = weekly::evaluate(&facts, &filesystems, &errors, &p.cfg.thresholds(), p.env.now);
    let removed = if p.cfg.clean_own_temp { clean(p.env, p.ocr_tmp).await } else { own_temp::Removed::default() };
    if !removed.paths.is_empty() {
        tracing::info!(count = removed.paths.len(), bytes = removed.bytes, "weekly health check: KAgent's own temp files removed: {}", removed.paths.iter().map(|x| x.display().to_string()).collect::<Vec<_>>().join(", "));
    }
    let trend = record(p, &findings, &not_read);
    let mut line = weekly::result_line(&findings, removed.line().as_deref(), &not_read);
    if let Some(t) = history::trend_line(&trend) {
        line.push_str(&format!(". {t}"));
    }
    Checked { findings, line }
}

async fn clean(env: &Env, ocr_tmp: Option<&Path>) -> own_temp::Removed {
    let (roots, tmp, proc_root, uid, now): (Vec<PathBuf>, Option<PathBuf>, PathBuf, u32, i64) = (env.ram_roots.clone(), ocr_tmp.map(Path::to_path_buf), env.proc_root.clone(), env.uid, env.now);
    tokio::task::spawn_blocking(move || own_temp::clean(&own_temp::Spec { ram_roots: &roots, ocr_tmp: tmp.as_deref(), proc_root: &proc_root, uid, now })).await.unwrap_or_default()
}

/// Add this run to the history file and give the trend; a file that cannot be written is a warning, never a failed run.
fn record(p: &Parts<'_>, findings: &[Finding], not_read: &[String]) -> Vec<history::Trend> {
    let Some(path) = p.history else { return Vec::new() };
    let mut h = history::History::load(path);
    h.push(history::Run { time: p.env.now, findings: findings.iter().map(history::point).collect(), unread: history::unread_areas(not_read) });
    if let Err(e) = h.save(path) {
        tracing::warn!("the weekly health history could not be saved: {e}");
    }
    h.trend()
}
