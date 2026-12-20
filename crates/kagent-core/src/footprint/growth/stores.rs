//! The stores of the table in docs/specs/footprint.md section 7.2 and what is trimmed in each.

use std::path::{Path, PathBuf};

use super::safe::{Entry, Root};
use super::*;

/// The window's and the reader's browser profiles (never `browser-profile`, the agent's browser with the owner's logins).
const PROFILES: [&str; 4] = ["app-profile", "widget-profile", "reader-profile", "window-profile"];
/// Profiles that are not Chromium's: `window-profile` is the Tauri host's WebKit data (token in its local storage). Its cache
/// folder names are not known with certainty, so nothing of it is trimmed and it is not measured as a Chromium cache.
const NOT_TRIMMED: [&str; 1] = ["window-profile"];
/// Cache folders inside a profile (a cache is rebuilt; nothing else of a profile is touched).
const CACHE_DIRS: [&str; 7] = ["Cache", "Code Cache", "GPUCache", "GrShaderCache", "ShaderCache", "DawnCache", "Service Worker/CacheStorage"];
/// Folders the temp-file rule does not enter.
const TMP_SKIP: [&str; 9] = ["models", "prompt-cache", "app-profile", "widget-profile", "widget-profile.retired", "reader-profile", "window-profile", "browser-profile", "worktrees"];

pub(super) struct Rule<'a> {
    pub store: &'a str,
    pub max_age: Option<i64>,
    pub max_bytes: Option<u64>,
    /// A file written within this many seconds is never removed (a tool may still use it).
    pub guard: i64,
    pub keep: &'a dyn Fn(&Entry) -> bool,
}

/// Trim `files` by the rule: the old ones first, then the oldest until the total fits. Files the rule does not apply to (`keep`) are
/// neither counted nor removed.
pub(super) fn apply(root: &Root, files: Vec<Entry>, rule: &Rule, now: i64, report: &mut Report) {
    let mut files: Vec<Entry> = files.into_iter().filter(|e| (rule.keep)(e)).collect();
    files.sort_by(|a, b| a.mtime.cmp(&b.mtime).then_with(|| a.path.cmp(&b.path)));
    let mut total: u64 = files.iter().map(|e| e.len).sum();
    let mut done = Trimmed { store: rule.store.into(), ..Default::default() };
    for e in &files {
        let old = rule.max_age.is_some_and(|age| now - e.mtime > age);
        let big = rule.max_bytes.is_some_and(|cap| total > cap);
        if !(old || big) || now - e.mtime < rule.guard {
            continue;
        }
        match root.remove(e) {
            Ok(()) => {
                total -= e.len;
                done.files += 1;
                done.bytes += e.len;
            }
            Err(err) => report.errors.push(Skipped { store: rule.store.into(), why: format!("{}: {err}", e.path.display()) }),
        }
    }
    if done.files > 0 {
        report.trimmed.push(done);
    }
}

fn days(d: u32) -> Option<i64> {
    (d > 0).then(|| i64::from(d) * DAY)
}

fn dir_or_skip(root: &Root, rel: &str, store: &str, report: &mut Report) -> Option<PathBuf> {
    match root.store_dir(rel) {
        Ok(d) => d,
        Err(why) => {
            report.skipped.push(Skipped { store: store.into(), why });
            None
        }
    }
}

fn is_image_file(e: &Entry) -> bool {
    let ext = e.path.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") && e.len >= IMAGE_MIN
}

fn is_tmp(e: &Entry) -> bool {
    e.path.extension().and_then(|x| x.to_str()) == Some("tmp")
}

fn sessions_images(root: &Root) -> Vec<Entry> {
    let Ok(Some(dir)) = root.store_dir("sessions") else { return Vec::new() };
    root.subdirs(&dir).into_iter().filter(|d| d.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".images"))).flat_map(|d| root.files(&d, 0)).collect()
}

fn cache_dirs(root: &Root, profile: &str) -> Vec<PathBuf> {
    let Ok(Some(p)) = root.store_dir(profile) else { return Vec::new() };
    let mut out = Vec::new();
    for base in [p.clone(), p.join("Default")] {
        for c in CACHE_DIRS {
            let d = base.join(c);
            if std::fs::symlink_metadata(&d).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()) {
                out.push(d);
            }
        }
    }
    out
}

fn in_use(root: &Root, profile: &str) -> bool {
    root.store_dir(profile).ok().flatten().is_some_and(|p| std::fs::symlink_metadata(p.join("SingletonLock")).is_ok())
}

pub(super) fn trim_all(root: &Root, caps: &Caps, now: i64, report: &mut Report) {
    let always = |_: &Entry| true;
    if let Some(d) = dir_or_skip(root, "logs", "logs", report) {
        let rule = Rule { store: "logs", max_age: None, max_bytes: Some(u64::from(caps.logs_max_mb) * MB), guard: DAY, keep: &always };
        apply(root, root.files(&d, 0), &rule, now, report);
    }
    if let Some(d) = dir_or_skip(root, "screenshots", "screenshots", report) {
        let rule = Rule { store: "screenshots", max_age: days(caps.screenshot_days), max_bytes: Some(SCREENSHOTS_MAX), guard: HOUR, keep: &always };
        apply(root, root.files(&d, 2), &rule, now, report);
    }
    if let Some(d) = dir_or_skip(root, "task-out", "task-out", report) {
        let rule = Rule { store: "task-out", max_age: days(caps.task_out_days), max_bytes: Some(TASK_OUT_MAX), guard: HOUR, keep: &always };
        apply(root, root.files(&d, 0), &rule, now, report);
    }
    if caps.image_days > 0 {
        let rule = Rule { store: "session images", max_age: days(caps.image_days), max_bytes: None, guard: 0, keep: &is_image_file };
        apply(root, sessions_images(root), &rule, now, report);
    }
    if let Some(d) = dir_or_skip(root, "prompt-cache", "prompt-cache", report) {
        // The router's saved prompts: the oldest first; a prompt that goes is read again from the start next time.
        let rule = Rule { store: "prompt-cache", max_age: None, max_bytes: Some(u64::from(caps.prompt_cache_max_mb) * MB), guard: HOUR, keep: &always };
        apply(root, root.files(&d, 2), &rule, now, report);
    }
    caches(root, caps, now, report);
    let mut tmps = root.files(root.path(), 0);
    for d in root.subdirs(root.path()) {
        if d.file_name().and_then(|n| n.to_str()).is_some_and(|n| !TMP_SKIP.contains(&n)) {
            tmps.extend(root.files(&d, 0));
        }
    }
    let rule = Rule { store: "temp files", max_age: Some(DAY), max_bytes: None, guard: DAY, keep: &is_tmp };
    apply(root, tmps, &rule, now, report);
}

fn caches(root: &Root, caps: &Caps, now: i64, report: &mut Report) {
    let cap = u64::from(caps.cache_max_mb) * MB;
    for profile in PROFILES.into_iter().filter(|p| !NOT_TRIMMED.contains(p)) {
        let files: Vec<Entry> = cache_dirs(root, profile).iter().flat_map(|d| root.files(d, 6)).collect();
        let total: u64 = files.iter().map(|e| e.len).sum();
        if total <= cap {
            continue;
        }
        if in_use(root, profile) {
            report.skipped.push(Skipped { store: format!("{profile} cache"), why: format!("{profile} is in use ({} MB over the cap): its cache is left", (total - cap) / MB) });
            continue;
        }
        // A cache is rebuilt: all of it goes, not just the excess.
        let rule = Rule { store: &format!("{profile} cache"), max_age: Some(-1), max_bytes: None, guard: 0, keep: &|_| true };
        apply(root, files, &rule, now, report);
    }
}

fn dir_bytes(root: &Root, dir: &Path, depth: usize) -> u64 {
    root.files(dir, depth).iter().map(|e| e.len).sum()
}

fn info(root: &Root, id: &'static str, rel: &str, depth: usize, cap: Option<u64>, trims: &'static str, never: &'static str) -> StoreInfo {
    let dir = root.store_dir(rel).ok().flatten();
    let bytes = dir.map_or(0, |d| dir_bytes(root, &d, depth));
    StoreInfo { id, path: format!("{}/{rel}", root.path().display()), bytes, cap, over: cap.is_some_and(|c| bytes > c), trims, never }
}

pub(super) fn measure(root: &Root, caps: &Caps) -> Vec<StoreInfo> {
    let mut v = vec![
        info(root, "logs", "logs", 0, Some(u64::from(caps.logs_max_mb) * MB), "the oldest file first", "a file of the last 24 hours"),
        info(root, "screenshots", "screenshots", 2, Some(SCREENSHOTS_MAX), "older than screenshotDays, then the oldest", "a file of the last hour"),
        info(root, "task-out", "task-out", 0, Some(TASK_OUT_MAX), "older than taskOutDays, then the oldest", "a file of the last hour"),
        info(root, "prompt-cache", "prompt-cache", 2, Some(u64::from(caps.prompt_cache_max_mb) * MB), "the oldest saved prompt of the local models first", "a file of the last hour"),
    ];
    let images: u64 = sessions_images(root).iter().map(|e| e.len).sum();
    v.push(StoreInfo { id: "session-images", path: format!("{}/sessions/*.images", root.path().display()), bytes: images, cap: None, over: false, trims: "images of 64 KB or more older than imageDays", never: "the conversation, its artifacts" });
    let caches: u64 = PROFILES.iter().filter(|p| !NOT_TRIMMED.contains(p)).flat_map(|p| cache_dirs(root, p)).map(|d| dir_bytes(root, &d, 6)).sum();
    v.push(StoreInfo { id: "browser-caches", path: format!("{}/*-profile caches", root.path().display()), bytes: caches, cap: Some(u64::from(caps.cache_max_mb) * MB), over: caches > u64::from(caps.cache_max_mb) * MB, trims: "the cache folders of the window's profiles, over the cap, when not in use", never: "cookies, settings, browser-profile" });
    let wal: u64 = wal_files(root.path()).iter().map(|(_, n)| n).sum();
    v.push(StoreInfo { id: "database-logs", path: format!("{}/*.sqlite-wal", root.path().display()), bytes: wal, cap: Some(WAL_MAX), over: wal_files(root.path()).iter().any(|(_, n)| *n > WAL_MAX), trims: "folded into the database (no row removed)", never: "the databases" });
    let audit: u64 = root.files(root.path(), 0).iter().filter(|e| e.path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("audit") && n.ends_with(".jsonl"))).map(|e| e.len).sum();
    v.push(StoreInfo { id: "audit", path: format!("{}/audit*.jsonl", root.path().display()), bytes: audit, cap: None, over: false, trims: "sealed at auditRotateMb, never deleted", never: "all of it" });
    v.push(info(root, "sessions", "sessions", 1, None, "images only (above)", "conversations and artifacts"));
    v.push(info(root, "changes", "changes", 0, None, "nothing (the weekly check offers entries over 180 days to the owner)", "the change journal"));
    v
}
