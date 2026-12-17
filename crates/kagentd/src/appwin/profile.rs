//! The window's browser profile (footprint.md section 8.3): one, `<data>/app-profile`, for the main window and the widget. An
//! older installation also has `<data>/widget-profile` (the plan measured 147 MB and 133 MB). Nothing reads it any more; the
//! first start of the window retires it. Only KAgent's own folders are touched: never the owner's browser profile,
//! never `browser-profile` (the agent's browser) or `reader-profile` (the reader's).

use std::path::{Path, PathBuf};

/// The profile of the app window and the widget.
pub fn path(data: &Path) -> PathBuf {
    data.join("app-profile")
}

/// What an old second profile is renamed to.
pub const RETIRED: &str = "widget-profile.retired";

/// Cache folders of a Chromium profile: rebuilt data, the same list the growth sweep trims (`footprint/growth/stores.rs`).
const CACHES: [&str; 7] = ["Cache", "Code Cache", "GPUCache", "GrShaderCache", "ShaderCache", "DawnCache", "Service Worker/CacheStorage"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// There was no second profile.
    Nothing,
    /// The second profile is retired: its caches removed, the rest renamed.
    Retired { freed_bytes: u64 },
    /// A browser has it open: left as it is, tried again at the next start.
    InUse,
    /// A step failed: everything that was there is still there and usable.
    Failed(String),
}

/// Whether a browser has the profile open: `SingletonLock` is a symlink to `<host>-<pid>`, and the pid is alive.
pub fn in_use(profile: &Path) -> bool {
    let Ok(target) = std::fs::read_link(profile.join("SingletonLock")) else { return false };
    let pid = target.to_string_lossy().rsplit('-').next().and_then(|p| p.parse::<u32>().ok());
    pid.is_some_and(|p| Path::new(&format!("/proc/{p}")).exists())
}

fn size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return 0 };
    if !meta.is_dir() {
        return meta.len();
    }
    std::fs::read_dir(path).map(|rd| rd.flatten().map(|e| size(&e.path())).sum()).unwrap_or(0)
}

/// The one-time migration (idempotent): `<data>/widget-profile` is retired. Its cache folders are removed (rebuilt data);
/// the rest (cookies, local storage, preferences) is NOT deleted: the folder is renamed to `widget-profile.retired`, so
/// the owner decides (the Disk page lists it). Nothing of it is merged into `app-profile`: Chromium's stores are not
/// safe to merge, and the widget's page keeps what it needs in the daemon. A failure leaves the old folder where it was.
pub fn migrate(data: &Path) -> Outcome {
    let old = data.join("widget-profile");
    if !old.is_dir() {
        return Outcome::Nothing;
    }
    if in_use(&old) || in_use(&path(data)) {
        return Outcome::InUse;
    }
    let target = data.join(RETIRED);
    if target.exists() {
        return Outcome::Failed(format!("{} exists already", target.display()));
    }
    // Rename first: if it fails nothing was removed.
    if let Err(e) = std::fs::rename(&old, &target) {
        tracing::warn!("window: the second profile stays where it is: {e}");
        return Outcome::Failed(e.to_string());
    }
    let mut freed = 0;
    for dir in [&target, &target.join("Default")] {
        for cache in CACHES {
            let p = dir.join(cache);
            if p.is_dir() {
                let n = size(&p);
                if std::fs::remove_dir_all(&p).is_ok() {
                    freed += n;
                }
            }
        }
    }
    tracing::info!("window: the second profile is retired ({freed} bytes of cache removed)");
    Outcome::Retired { freed_bytes: freed }
}

#[cfg(test)]
mod tests;
