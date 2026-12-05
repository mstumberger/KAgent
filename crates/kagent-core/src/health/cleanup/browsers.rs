//! Browser caches (docs/specs/health.md section 7.2, group `browsers`): the cache folders of Brave, Chrome, Chromium and Firefox under
//! `$XDG_CACHE_HOME`, one item per folder, moved to the trash. Nothing else of a browser is ever a candidate: `candidates` is the one
//! closed list, used to list and again to check a removal. A link at any level is skipped, a running browser makes its items `inUse`.

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::guard::clean_text;
use super::model::*;
use super::scan;
use super::Cx;
use crate::health::procfs::Holders;
use crate::health::walk;

/// Chromium family: the folder under the cache home, and the names of the programs that run it.
const CHROMIUM: [(&str, &str, &[&str]); 3] = [
    ("Brave", "BraveSoftware/Brave-Browser", &["brave", "brave-browser"]),
    ("Google Chrome", "google-chrome", &["chrome", "google-chrome"]),
    ("Chromium", "chromium", &["chromium", "chromium-browser"]),
];
const CHROMIUM_CACHES: [&str; 3] = ["Cache", "Code Cache", "GPUCache"];
const FIREFOX: (&str, &str, &[&str]) = ("Firefox", "mozilla/firefox", &["firefox", "firefox-bin"]);

/// One cache folder that may be offered.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub browser: &'static str,
    pub profile: String,
    pub cache: &'static str,
    /// The browser's folder under the cache home.
    pub root: PathBuf,
    pub path: PathBuf,
    pub parent: PathBuf,
    pub exes: &'static [&'static str],
}

fn real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

fn chromium_profile(name: &str) -> bool {
    name == "Default" || name.strip_prefix("Profile ").is_some_and(|n| !n.is_empty() && n.len() <= 4 && n.chars().all(|c| c.is_ascii_digit()))
}

/// `abcd1234.default-release`: eight letters or digits, a dot, then a plain name.
fn firefox_profile(name: &str) -> bool {
    let Some((id, rest)) = name.split_once('.') else { return false };
    id.len() == 8 && id.chars().all(|c| c.is_ascii_alphanumeric()) && !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || "-_. ".contains(c)) && !rest.contains("..")
}

fn profiles(root: &Path, ok: fn(&str) -> bool) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(root) else { return Vec::new() };
    let mut v: Vec<String> = rd.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)).filter(|n| ok(n) && real_dir(&root.join(n))).collect();
    v.sort();
    v
}

/// Every cache folder that exists, is a real folder at every level, and has one of the closed names. Pure on the file system: no size, no process.
pub fn candidates(cache_home: &Path) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (browser, rel, exes) in CHROMIUM {
        let root = cache_home.join(rel);
        if !real_dir(&root) {
            continue;
        }
        for profile in profiles(&root, chromium_profile) {
            let parent = root.join(&profile);
            for cache in CHROMIUM_CACHES {
                let path = parent.join(cache);
                if real_dir(&path) {
                    out.push(Candidate { browser, profile: profile.clone(), cache, root: root.clone(), path, parent: parent.clone(), exes });
                }
            }
        }
    }
    let (browser, rel, exes) = FIREFOX;
    let root = cache_home.join(rel);
    if real_dir(&root) {
        for profile in profiles(&root, firefox_profile) {
            let parent = root.join(&profile);
            let path = parent.join("cache2");
            if real_dir(&path) {
                out.push(Candidate { browser, profile, cache: "cache2", root: root.clone(), path, parent, exes });
            }
        }
    }
    out
}

/// The browser runs: a process whose program has one of the browser's names, or any process holds a file in its cache folder.
pub fn running(c: &Candidate, holders: &Holders) -> Option<u32> {
    holders.paths.iter().find(|(_, p)| p.file_name().is_some_and(|n| c.exes.iter().any(|e| n == std::ffi::OsStr::new(e))) && !p.starts_with(&c.root)).map(|(pid, _)| *pid).or_else(|| holders.holding(&c.root).first().copied())
}

/// The candidate whose folder is exactly `path`, as the collector would list it now.
pub fn candidate_for(cache_home: &Path, path: &Path) -> Option<Candidate> {
    candidates(cache_home).into_iter().find(|c| c.path == path)
}

pub fn list(cx: &Cx) -> GroupList {
    let holders = cx.holders();
    let mut per_browser: BTreeMap<&str, u64> = BTreeMap::new();
    let mut items = Vec::new();
    let mut partial = None;
    for c in candidates(&cx.dirs.cache_home) {
        if let Some(why) = cx.budget.stop() {
            partial = Some(why);
            break;
        }
        let size = walk::size_of(&c.path, Some(cx.budget.within(10)));
        let Ok(m) = std::fs::symlink_metadata(&c.path) else { continue };
        if m.uid() != cx.env.uid {
            continue;
        }
        let newest = scan::newest_mtime(&c.path, 2, &cx.budget).unwrap_or(m.mtime());
        *per_browser.entry(c.browser).or_default() += size.bytes;
        let item = Item::new(format!("browsers:{}", c.path.display()), "cache", clean_text(&format!("{} - {} - {}", c.browser, c.profile, c.cache), 100), size.bytes).path(&c.path).used(Some(newest)).detail(c.browser);
        items.push(match running(&c, &holders) {
            Some(pid) => item.blocked(State::InUse, format!("{} is running (pid {pid}): close it first", c.browser)),
            None => item.warn("The browser builds it again by itself: pages load slower once. Moved to the trash: the space is freed when the trash is emptied.").plan(State::Safe, Plan::Trash { path: c.path.clone(), parent: c.parent.clone() }),
        });
    }
    let mut list = GroupList::finish(Group::Browsers, items, cx.env.now);
    if !per_browser.is_empty() {
        let sizes = per_browser.iter().map(|(b, n)| format!("{b} {}", crate::health::parse::human(*n))).collect::<Vec<_>>().join(", ");
        list.note = Some(match list.note.take() {
            Some(n) => format!("{n}. {sizes}"),
            None => sizes,
        });
    }
    if let Some(why) = partial {
        list = list.cut(why);
    }
    list
}

/// The removal check: the path is one the collector lists now, no link on the way, no process runs the browser.
pub fn check_removal(cx: &Cx, path: &Path, parent: &Path, holders: &Holders) -> Result<(), String> {
    let Some(c) = candidate_for(&cx.dirs.cache_home, path) else { return Err("not a browser cache folder (or a link is on the way): not removed".into()) };
    if c.parent != parent {
        return Err("not directly in its profile folder".into());
    }
    if let Some(pid) = running(&c, holders) {
        return Err(format!("{} is running (pid {pid}): close it first", c.browser));
    }
    Ok(())
}
