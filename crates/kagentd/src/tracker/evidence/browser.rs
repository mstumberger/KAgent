//! Browser history (time-tracker.md section 11.2): the pages visited, from a COPY of the `History` database of each Brave, Chrome and
//! Chromium profile. The live file is locked by the browser and is never opened; `Cookies`, `Login Data` and `Web Data` are never touched.
//! Private windows are not written to `History` by the browser at all.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection};

use super::{Ctx, Item, Outcome};

const SOURCE: &str = "browser";
const BROWSERS: [&str; 5] = [".config/BraveSoftware/Brave-Browser", ".config/BraveSoftware/Brave-Browser-Beta", ".config/google-chrome", ".config/chromium", ".config/microsoft-edge"];
/// A database bigger than this is not copied.
const MAX_DB: u64 = 512 << 20;
/// The same page again within this many seconds is one visit.
const SAME_PAGE: i64 = 60;
const WEBKIT_TO_UNIX: i64 = 11_644_473_600;

/// The profile folders that hold a `History` file.
pub fn profiles(sys: &super::sys::Sys) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for b in BROWSERS {
        let Ok(rd) = std::fs::read_dir(sys.at(b)) else { continue };
        let mut dirs: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.join("History").is_file()).filter(|p| p.file_name().is_some_and(|n| n == "Default" || n.to_string_lossy().starts_with("Profile "))).collect();
        dirs.sort();
        out.extend(dirs);
    }
    out
}

/// Copies the database (and its write-ahead file) into `into` and reads the visits of `[from, to)` from the copy.
pub fn read_history(profile: &Path, into: &Path, from: i64, to: i64, limit: usize) -> Result<Vec<Item>, String> {
    let db = profile.join("History");
    if std::fs::metadata(&db).map_err(|e| e.to_string())?.len() > MAX_DB {
        return Err("the history database is too big to copy".into());
    }
    let copy = into.join("History");
    std::fs::copy(&db, &copy).map_err(|e| format!("copy: {e}"))?;
    let wal = profile.join("History-wal");
    if wal.is_file() {
        let _ = std::fs::copy(&wal, into.join("History-wal"));
    }
    let conn = Connection::open(&copy).map_err(|e| e.to_string())?;
    let mut q = conn
        .prepare("SELECT v.visit_time, u.url, u.title FROM visits v JOIN urls u ON u.id = v.url WHERE v.visit_time >= ?1 AND v.visit_time < ?2 ORDER BY v.visit_time LIMIT ?3")
        .map_err(|e| e.to_string())?;
    let rows = q
        .query_map(params![(from + WEBKIT_TO_UNIX) * 1_000_000, (to + WEBKIT_TO_UNIX) * 1_000_000, limit as i64 * 4], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
        .map_err(|e| e.to_string())?;
    let mut items: Vec<Item> = Vec::new();
    for (t, url, title) in rows.flatten() {
        let at = t / 1_000_000 - WEBKIT_TO_UNIX;
        if !(url.starts_with("http://") || url.starts_with("https://")) || items.iter().rev().take(20).any(|i| i.detail == url && at - i.end <= SAME_PAGE) {
            continue;
        }
        let n = items.iter().filter(|i| i.start == at).count();
        items.push(Item::new(SOURCE, "page", format!("page:{at}:{n}"), at, at, if title.trim().is_empty() { url.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("").to_string() } else { title }).detail(url));
    }
    Ok(items)
}

/// A private temporary folder, removed when it goes out of scope (the copy of a history database is never left behind).
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Option<Self> {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
        let dir = std::env::temp_dir().join(format!("kagent-history-{}-{nanos}", std::process::id()));
        std::fs::create_dir(&dir).ok()?;
        let _ = std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        Some(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub async fn collect(ctx: &Ctx<'_>) -> Outcome {
    let found = profiles(ctx.sys);
    if found.is_empty() {
        return Outcome::Unavailable("no Brave, Chrome, Chromium or Edge profile with a history was found under ~/.config".into());
    }
    let limit = ctx.cfg.evidence.max_items as usize;
    let (mut items, mut errors, mut read) = (Vec::new(), Vec::new(), 0);
    for p in found {
        let Some(tmp) = Scratch::new() else { return Outcome::Unavailable("no temporary folder to copy the history into".into()) };
        match read_history(&p, &tmp.0, ctx.from, ctx.to, limit) {
            Ok(v) => {
                items.extend(v);
                read += 1;
            }
            Err(e) => errors.push(e),
        }
    }
    if read == 0 {
        return Outcome::Unavailable(errors.join("; "));
    }
    items.sort_by_key(|i| i.start);
    Outcome::Items(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::evidence::sys::Sys;
    use crate::tracker::settings::TrackerSection;

    /// The tables and columns of a Chromium `History` database that the query uses (recorded shape: names only, invented rows).
    fn fixture(profile: &Path, rows: &[(i64, &str, &str)]) {
        std::fs::create_dir_all(profile).unwrap();
        let c = Connection::open(profile.join("History")).unwrap();
        c.execute_batch("CREATE TABLE urls(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR, visit_count INTEGER, last_visit_time INTEGER); CREATE TABLE visits(id INTEGER PRIMARY KEY, url INTEGER, visit_time INTEGER);").unwrap();
        for (n, (at, url, title)) in rows.iter().enumerate() {
            c.execute("INSERT INTO urls(id, url, title) VALUES (?1, ?2, ?3)", params![n as i64 + 1, url, title]).unwrap();
            c.execute("INSERT INTO visits(url, visit_time) VALUES (?1, ?2)", params![n as i64 + 1, (at + WEBKIT_TO_UNIX) * 1_000_000]).unwrap();
        }
    }

    #[test]
    fn visits_of_the_day_are_read_from_a_copy_and_a_repeat_is_one_visit() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("Default");
        fixture(&profile, &[(1_000_100, "https://docs.test/a?x=1", "Docs A"), (1_000_130, "https://docs.test/a?x=1", "Docs A"), (1_000_500, "https://git.test/pr/7", ""), (1_000_600, "chrome://settings", "Settings"), (5, "https://old.test/", "Old")]);
        let copy = tempfile::tempdir().unwrap();
        let items = read_history(&profile, copy.path(), 1_000_000, 1_086_400, 100).unwrap();
        assert_eq!(items.iter().map(|i| (i.start, i.title.as_str())).collect::<Vec<_>>(), [(1_000_100, "Docs A"), (1_000_500, "git.test")]);
        assert_eq!(items[0].detail, "https://docs.test/a?x=1", "the address is cut to host and path by the pipeline, not here");
        assert!(profile.join("History").is_file() && copy.path().join("History").is_file(), "read the copy");
    }

    #[tokio::test]
    async fn only_history_files_are_looked_for_and_no_profile_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let sys = Sys { home: dir.path().into(), path: None, timeout: std::time::Duration::from_secs(1) };
        let cfg = TrackerSection::default();
        let ctx = Ctx { sys: &sys, cfg: &cfg, from: 1_000_000, to: 1_086_400 };
        assert!(matches!(collect(&ctx).await, Outcome::Unavailable(m) if m.contains("no Brave")));
        let brave = dir.path().join(".config/BraveSoftware/Brave-Browser");
        fixture(&brave.join("Default"), &[(1_000_100, "https://docs.test/a", "Docs A")]);
        std::fs::write(brave.join("Default/Cookies"), "secret").unwrap();
        fixture(&brave.join("Profile 2"), &[(1_000_200, "https://other.test/", "Other")]);
        std::fs::create_dir_all(brave.join("Crashpad")).unwrap();
        let Outcome::Items(items) = collect(&ctx).await else { panic!("available") };
        assert_eq!(items.len(), 2);
        assert!(!items.iter().any(|i| i.title.contains("secret")));
    }
}
