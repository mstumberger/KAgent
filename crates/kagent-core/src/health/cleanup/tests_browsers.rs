//! The browser caches group (docs/specs/health.md section 7.2 "Browser caches"): trees shaped like Brave, Chrome, Chromium and Firefox profiles.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::remove::{remove_items, Confirm};
use super::tests::*;
use super::*;
use crate::health::tests_fix::{world, World};

const CACHES: [&str; 7] = [
    ".cache/BraveSoftware/Brave-Browser/Default/Cache/a.bin",
    ".cache/BraveSoftware/Brave-Browser/Default/Code Cache/b.bin",
    ".cache/BraveSoftware/Brave-Browser/Profile 1/GPUCache/c.bin",
    ".cache/google-chrome/Default/Cache/d.bin",
    ".cache/chromium/Default/Cache/e.bin",
    ".cache/mozilla/firefox/abcd1234.default-release/cache2/f.bin",
    ".cache/mozilla/firefox/wxyz5678.dev-edition/cache2/g.bin",
];

/// What a browser must keep: profiles, cookies, history, logins, extensions, sessions, and caches of places the group never reads.
const KEPT: [&str; 20] = [
    ".config/BraveSoftware/Brave-Browser/Default/Cookies",
    ".config/BraveSoftware/Brave-Browser/Default/History",
    ".config/BraveSoftware/Brave-Browser/Default/Login Data",
    ".config/BraveSoftware/Brave-Browser/Default/Extensions/x/manifest.json",
    ".config/BraveSoftware/Brave-Browser/Default/Cache/h.bin",
    ".config/google-chrome/Default/Sessions/Session_1",
    ".cache/BraveSoftware/Brave-Browser/Default/Local Storage/leveldb/000003.log",
    ".cache/BraveSoftware/Brave-Browser/Default/Cookies",
    ".cache/BraveSoftware/Brave-Browser/Default/Service Worker/CacheStorage/x",
    ".cache/BraveSoftware/Brave-Browser/Profile X/Cache/i.bin",
    ".cache/BraveSoftware/Brave-Browser/Local State",
    ".cache/google-chrome/Default/History",
    ".cache/chromium/Default/Login Data",
    ".cache/mozilla/firefox/abcd1234.default-release/cookies.sqlite",
    ".cache/mozilla/firefox/abcd1234.default-release/places.sqlite",
    ".cache/mozilla/firefox/abcd1234.default-release/key4.db",
    ".cache/mozilla/firefox/abcd1234.default-release/storage/default/x",
    ".cache/mozilla/firefox/Crash Reports/j.bin",
    ".mozilla/firefox/abcd1234.default-release/cache2/k.bin",
    ".mozilla/firefox/abcd1234.default-release/cookies.sqlite",
];

fn build(w: &World) {
    for p in CACHES.iter().chain(KEPT.iter()) {
        put(&w.env.home.join(p), 3000);
    }
}

fn files(root: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(p) = stack.pop() {
        let m = std::fs::symlink_metadata(&p).unwrap();
        if m.is_dir() {
            stack.extend(std::fs::read_dir(&p).unwrap().flatten().map(|e| e.path()));
        } else {
            out.insert(p);
        }
    }
    out
}

fn confirm(l: &GroupList, ids: &[String]) -> Confirm {
    Confirm { count: ids.len(), bytes: ids.iter().map(|id| find(l, id).bytes).sum() }
}

fn all_ids(l: &GroupList) -> Vec<String> {
    l.items.iter().filter(|i| i.removable).map(|i| i.id.clone()).collect()
}

#[tokio::test]
async fn only_the_named_cache_folders_are_listed_with_the_size_per_browser() {
    let w = world();
    build(&w);
    let c = cx(&w, Fake::new(&[], &[]));
    let l = list_group(Group::Browsers, &c).await;
    let got: BTreeSet<String> = l.items.iter().map(|i| i.path.clone().unwrap()).collect();
    let want: BTreeSet<String> = CACHES.iter().map(|p| w.env.home.join(p).parent().unwrap().display().to_string()).collect();
    assert_eq!(got, want);
    assert!(l.items.iter().all(|i| i.removable && i.state == State::Safe && i.how == "moved to the trash" && i.id.starts_with("browsers:")));
    let note = l.note.as_deref().unwrap();
    assert!(note.contains("Brave ") && note.contains("Firefox ") && note.contains("Chromium ") && note.contains("Google Chrome "), "{note}");
    assert!(l.items.iter().any(|i| i.title == "Brave - Profile 1 - GPUCache" && i.detail == "Brave"));
}

#[tokio::test]
async fn removing_every_item_moves_only_cache_folders_and_keeps_all_else() {
    let w = world();
    build(&w);
    let before = files(&w.env.home);
    let c = cx(&w, Fake::new(&[], &[]));
    let l = list_group(Group::Browsers, &c).await;
    let ids = all_ids(&l);
    assert_eq!(ids.len(), CACHES.len());
    let out = remove_items(&c, &w.ctx, Group::Browsers, &l, &ids, confirm(&l, &ids)).await.unwrap();
    assert!(out.iter().all(|r| r.ok && r.trashed), "{out:?}");
    let after = files(&w.env.home);
    let gone: BTreeSet<PathBuf> = before.difference(&after).cloned().collect();
    let want: BTreeSet<PathBuf> = CACHES.iter().map(|p| w.env.home.join(p)).collect();
    assert_eq!(gone, want, "exactly the cache files left the home");
    for k in KEPT {
        assert!(w.env.home.join(k).exists(), "{k} must survive");
    }
}

#[tokio::test]
async fn a_link_at_any_level_is_not_listed_and_a_forged_item_for_it_is_refused_with_the_target_intact() {
    let w = world();
    build(&w);
    let out = w.root.join("outside");
    for (p, size) in [("victim/Default/Cache/z.bin", 4000), ("victim2/Cache/z.bin", 4000), ("victim3/cache2/z.bin", 4000)] {
        put(&out.join(p), size);
    }
    let h = &w.env.home;
    // the profile folder is a link; the cache folder is a link; the browser's folder is a link; a Firefox profile is a link
    std::os::unix::fs::symlink(out.join("victim2"), h.join(".cache/BraveSoftware/Brave-Browser/Profile 2")).unwrap();
    std::fs::remove_dir_all(h.join(".cache/chromium/Default/Cache")).unwrap();
    std::os::unix::fs::symlink(out.join("victim/Default/Cache"), h.join(".cache/chromium/Default/Cache")).unwrap();
    std::fs::remove_dir_all(h.join(".cache/google-chrome")).unwrap();
    std::os::unix::fs::symlink(out.join("victim"), h.join(".cache/google-chrome")).unwrap();
    std::os::unix::fs::symlink(out.join("victim3"), h.join(".cache/mozilla/firefox/qqqq9999.linked")).unwrap();
    let c = cx(&w, Fake::new(&[], &[]));
    let l = list_group(Group::Browsers, &c).await;
    assert!(l.items.iter().all(|i| !i.path.as_deref().unwrap().contains("Profile 2") && !i.path.as_deref().unwrap().contains("chromium") && !i.path.as_deref().unwrap().contains("google-chrome") && !i.path.as_deref().unwrap().contains("qqqq9999")), "{:?}", l.items.iter().map(|i| &i.path).collect::<Vec<_>>());
    assert_eq!(l.items.len(), 5, "the real Brave and Firefox folders remain");
    // a client or a stale list names them anyway: the remover recomputes and refuses
    let before = files(&out);
    for path in [h.join(".cache/BraveSoftware/Brave-Browser/Profile 2/Cache"), h.join(".cache/chromium/Default/Cache"), h.join(".cache/google-chrome/Default/Cache"), h.join(".cache/mozilla/firefox/qqqq9999.linked/cache2"), h.join(".cache/BraveSoftware/Brave-Browser/Default/Cookies"), h.join(".config/BraveSoftware/Brave-Browser/Default/Cache"), h.join(".mozilla/firefox/abcd1234.default-release/cache2")] {
        let parent = path.parent().unwrap().to_path_buf();
        let item = Item::new(format!("browsers:{}", path.display()), "cache", "forged", 10).path(&path).plan(State::Safe, Plan::Trash { path: path.clone(), parent });
        let forged = GroupList { group: Some(Group::Browsers), items: vec![item.clone()], ..Default::default() };
        let r = remove_items(&c, &w.ctx, Group::Browsers, &forged, std::slice::from_ref(&item.id), Confirm { count: 1, bytes: 10 }).await.unwrap();
        assert!(!r[0].ok && !r[0].trashed, "{}: {:?}", path.display(), r);
    }
    assert_eq!(files(&out), before, "nothing outside was touched");
    assert!(h.join(".cache/BraveSoftware/Brave-Browser/Default/Cookies").exists() && h.join(".mozilla/firefox/abcd1234.default-release/cache2/k.bin").exists());
    // an id the list never had is refused before anything runs
    let id = format!("browsers:{}", h.join(".cache/chromium/Default/Cache").display());
    assert!(remove_items(&c, &w.ctx, Group::Browsers, &l, &[id], Confirm { count: 1, bytes: 0 }).await.is_err());
}

#[tokio::test]
async fn a_running_browser_is_in_use_and_its_removal_is_refused_even_after_the_list() {
    let w = world();
    build(&w);
    let c = cx(&w, Fake::new(&[], &[]));
    let l = list_group(Group::Browsers, &c).await;
    // Brave runs: its program is named brave
    std::fs::create_dir_all(w.root.join("proc/42")).unwrap();
    std::os::unix::fs::symlink("/opt/brave.com/brave/brave", w.root.join("proc/42/exe")).unwrap();
    // something holds a file in the Chromium cache folder
    std::fs::create_dir_all(w.root.join("proc/43")).unwrap();
    std::os::unix::fs::symlink(w.env.home.join(".cache/chromium/Default/Cache"), w.root.join("proc/43/cwd")).unwrap();
    let ids = all_ids(&l);
    let out = remove_items(&c, &w.ctx, Group::Browsers, &l, &ids, confirm(&l, &ids)).await.unwrap();
    for r in &out {
        let busy = r.id.contains("Brave-Browser") || r.id.contains("/chromium/");
        assert_eq!(r.ok, !busy, "{r:?}");
        if busy {
            assert!(r.error.as_deref().unwrap().contains("running"), "{r:?}");
        }
    }
    let l = list_group(Group::Browsers, &c).await;
    for i in &l.items {
        let busy = i.detail == "Brave" || i.detail == "Chromium";
        assert_eq!((i.state, i.removable), if busy { (State::InUse, false) } else { (State::Safe, true) }, "{}", i.title);
        if busy {
            assert!(i.warning.as_deref().unwrap().contains("is running"));
        }
    }
    for k in ["Default/Cache/a.bin", "Default/Code Cache/b.bin", "Profile 1/GPUCache/c.bin"] {
        assert!(w.env.home.join(".cache/BraveSoftware/Brave-Browser").join(k).exists());
    }
}

#[test]
fn the_agent_cannot_remove_from_the_group() {
    assert!(super::remove::names_a_group("browsers") && super::remove::names_a_group("cleanup:browsers") && super::remove::names_a_group("browsers:/home/x/.cache/chromium/Default/Cache"));
}
