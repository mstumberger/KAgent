//! What may be stored of a window (time-tracker.md section 4).

use std::path::{Path, PathBuf};

use chrono::{Datelike, NaiveDateTime};

use super::context::{expand_home, Detail};
use super::settings::{clock, TrackerSection};
use super::{Kind, Record};

/// A title as it is stored: through the redaction, then cut to `max` characters (the redaction first, so a secret is never cut in
/// half and left readable). Control characters go.
pub fn clean_title(title: &str, max: usize, redact: &dyn Fn(&str) -> String) -> String {
    let redacted = redact(title);
    let plain: String = redacted.chars().filter(|c| !c.is_control()).collect();
    let plain = plain.trim();
    if plain.chars().count() <= max {
        return plain.to_string();
    }
    let cut: String = plain.chars().take(max.saturating_sub(1)).collect();
    format!("{}\u{2026}", cut.trim_end())
}

/// Whether `local` is inside the work hours: a work day, from `workStart` to `workEnd`.
pub fn in_hours(cfg: &TrackerSection, local: NaiveDateTime) -> bool {
    let (Some(start), Some(end)) = (clock(&cfg.work_start), clock(&cfg.work_end)) else { return false };
    let day = local.weekday().number_from_monday() as u8;
    cfg.work_days.contains(&day) && local.time() >= start && local.time() < end
}

/// The work folders as paths (`~` expanded).
pub fn work_roots(cfg: &TrackerSection) -> Vec<PathBuf> {
    cfg.work_folders.iter().map(|f| expand_home(f.trim())).collect()
}

/// `folder` is a work folder or inside one.
pub fn under_a_root(folder: &str, roots: &[PathBuf]) -> bool {
    if folder.is_empty() {
        return false;
    }
    let folder = Path::new(folder);
    roots.iter().any(|r| folder.starts_with(r) || std::fs::canonicalize(r).is_ok_and(|c| folder.starts_with(c)))
}

pub(super) fn matches_any(list: &[String], text: &str) -> bool {
    let text = text.to_lowercase();
    list.iter().map(|p| p.trim().to_lowercase()).any(|p| !p.is_empty() && text.contains(&p))
}

/// What is stored of a window (time-tracker.md section 4). An excluded application or title is `excluded` with nothing else;
/// with work folders or an include list set, what is not under them is `outside` with nothing else; the rest is `work`.
pub fn classify(cfg: &TrackerSection, class: &str, title: &str, detail: &Detail, roots: &[PathBuf], redact: &(dyn Fn(&str) -> String + Sync)) -> Record {
    let bare = |kind| Record { kind: Some(kind), ..Default::default() };
    if matches_any(&cfg.exclude_apps, class) || matches_any(&cfg.exclude_titles, title) {
        return bare(Kind::Excluded);
    }
    let scoped = !roots.is_empty() || !cfg.include_apps.is_empty();
    if scoped && !under_a_root(&detail.folder, roots) && !matches_any(&cfg.include_apps, class) {
        return bare(Kind::Outside);
    }
    Record { kind: Some(Kind::Work), app: class.to_string(), title: clean_title(title, cfg.title_max as usize, redact), project: detail.project.clone(), folder: detail.folder.clone(), branch: detail.branch.clone() }
}
