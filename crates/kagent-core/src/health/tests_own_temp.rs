//! What the weekly check removes (docs/specs/health.md section 9.4): KAgent's own temp files and nothing else, on temporary folders.

use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::own_temp::*;

const DAYS: i64 = 86_400;

/// Every path under `root` (links are listed, never entered), as the sorted set a "before and after" compares.
fn tree(root: &Path) -> BTreeSet<String> {
    fn walk(p: &Path, out: &mut BTreeSet<String>) {
        out.insert(p.display().to_string());
        if std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                walk(&e.path(), out);
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(root, &mut out);
    out
}

fn age(path: &Path, secs_before_now: i64, now: i64) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs((now - secs_before_now) as u64);
    std::fs::File::open(path).unwrap().set_modified(t).unwrap();
}

struct World {
    dir: tempfile::TempDir,
    tmp: PathBuf,
    ocr: PathBuf,
    proc_root: PathBuf,
    owner: PathBuf,
    now: i64,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let (tmp, ocr, proc_root, owner) = (dir.path().join("tmp"), dir.path().join("data/ocr/tmp"), dir.path().join("proc"), dir.path().join("home/Documents"));
    for d in [&tmp, &ocr, &proc_root, &owner] {
        std::fs::create_dir_all(d).unwrap();
    }
    // The clock of the check is two days after the files were made: "old" is a day or more before it.
    let now = std::fs::metadata(&tmp).unwrap().mtime() + 2 * DAYS;
    World { dir, tmp, ocr, proc_root, owner, now }
}

impl World {
    fn spec<'a>(&'a self, roots: &'a [PathBuf]) -> Spec<'a> {
        Spec { ram_roots: roots, ocr_tmp: Some(&self.ocr), proc_root: &self.proc_root, uid: std::fs::metadata(&self.tmp).unwrap().uid(), now: self.now }
    }
}

#[test]
fn only_old_own_temp_entries_go_and_the_rest_of_the_tree_is_exactly_as_it_was() {
    let w = world();
    let roots = vec![w.tmp.clone()];
    // The owner's things: a document, a cache of the OCR bench, a test browser's profile, a folder that is not KAgent's.
    std::fs::write(w.owner.join("letter.txt"), "mine").unwrap();
    std::fs::create_dir_all(w.dir.path().join("home/.cache/kagent-ocr-bench")).unwrap();
    std::fs::write(w.dir.path().join("home/.cache/kagent-ocr-bench/model.bin"), "x").unwrap();
    std::fs::create_dir_all(w.tmp.join("puppeteer_dev_profile-abc")).unwrap();
    std::fs::write(w.tmp.join("notes.txt"), "not kagent's").unwrap();
    // KAgent's own: an old folder with a file, an old file, a fresh folder, a folder whose newest file is fresh, and files of the OCR folder.
    std::fs::create_dir_all(w.tmp.join("kagent-old/sub")).unwrap();
    std::fs::write(w.tmp.join("kagent-old/sub/a.bin"), vec![0u8; 5000]).unwrap();
    std::fs::write(w.tmp.join("kagent-old.sock"), "s").unwrap();
    std::fs::create_dir_all(w.tmp.join("kagent-fresh")).unwrap();
    std::fs::create_dir_all(w.tmp.join("kagent-mixed")).unwrap();
    std::fs::write(w.tmp.join("kagent-mixed/new.txt"), "n").unwrap();
    std::fs::write(w.ocr.join("read-old.png"), "i").unwrap();
    std::fs::write(w.ocr.join("read-fresh.png"), "i").unwrap();
    std::fs::create_dir_all(w.ocr.join("a-folder")).unwrap();
    for p in ["kagent-old/sub/a.bin", "kagent-old/sub", "kagent-old", "kagent-old.sock", "kagent-mixed"] {
        age(&w.tmp.join(p), 3 * DAYS, w.now);
    }
    age(&w.ocr.join("read-old.png"), 3 * DAYS, w.now);
    age(&w.ocr.join("a-folder"), 3 * DAYS, w.now);
    for p in ["kagent-fresh", "kagent-mixed/new.txt"] {
        age(&w.tmp.join(p), 3600, w.now);
    }
    age(&w.ocr.join("read-fresh.png"), 3600, w.now);
    let before = tree(w.dir.path());
    let out = clean(&w.spec(&roots));
    let after = tree(w.dir.path());
    let gone: BTreeSet<String> = before.difference(&after).cloned().collect();
    let t = |p: &str| w.tmp.join(p).display().to_string();
    let expected: BTreeSet<String> = [t("kagent-old"), t("kagent-old/sub"), t("kagent-old/sub/a.bin"), t("kagent-old.sock"), w.ocr.join("read-old.png").display().to_string()].into();
    assert_eq!(gone, expected, "exactly the old entries of the two rows went");
    assert!(after.difference(&before).next().is_none(), "nothing was created");
    assert_eq!(out.paths.len(), 3, "the folder, the socket and the capture");
    assert!(out.bytes >= 5000, "the folder's size counts: {}", out.bytes);
    assert!(out.line().unwrap().starts_with("removed 3 of KAgent's own temp files"), "{:?}", out.line());
    assert!(out.kept.iter().any(|k| k.contains("kagent-fresh") && k.contains("younger")) && out.kept.iter().any(|k| k.contains("kagent-mixed") && k.contains("younger")), "{:?}", out.kept);
    assert!(out.kept.iter().any(|k| k.contains("a-folder") && k.contains("only files")), "{:?}", out.kept);
    for kept in [w.owner.join("letter.txt"), w.tmp.join("notes.txt"), w.tmp.join("puppeteer_dev_profile-abc"), w.dir.path().join("home/.cache/kagent-ocr-bench/model.bin")] {
        assert!(kept.exists(), "{} is not KAgent's own temp file", kept.display());
    }
}

#[test]
fn a_link_is_removed_as_a_link_and_its_target_is_never_touched() {
    let w = world();
    let roots = vec![w.tmp.clone()];
    let secret = w.owner.join("letter.txt");
    std::fs::write(&secret, "mine").unwrap();
    // A link in the temp folder to the owner's folder, one in the OCR folder to the owner's file, and a link inside a removed folder.
    std::os::unix::fs::symlink(&w.owner, w.tmp.join("kagent-link")).unwrap();
    std::os::unix::fs::symlink(&secret, w.ocr.join("read-link.png")).unwrap();
    std::fs::create_dir_all(w.tmp.join("kagent-holder")).unwrap();
    std::os::unix::fs::symlink(&w.owner, w.tmp.join("kagent-holder/inner")).unwrap();
    age(&w.tmp.join("kagent-holder"), 3 * DAYS, w.now);
    // A link whose own mtime is "now" is young: the clock of the check is moved forward a week instead, so it is old.
    let mut spec = w.spec(&roots);
    spec.now += 7 * DAYS;
    let out = clean(&spec);
    assert!(!w.tmp.join("kagent-link").exists() && std::fs::symlink_metadata(w.tmp.join("kagent-link")).is_err(), "the link went");
    assert!(std::fs::symlink_metadata(w.ocr.join("read-link.png")).is_err() && !w.tmp.join("kagent-holder").exists());
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "mine", "the target of a link is never touched");
    assert!(w.owner.is_dir(), "nor a folder a link led to");
    assert_eq!(out.paths.len(), 3, "{:?}", out.paths);
}

#[test]
fn a_folder_a_process_holds_stays() {
    let w = world();
    let roots = vec![w.tmp.clone()];
    let held = w.tmp.join("kagent-held");
    std::fs::create_dir_all(&held).unwrap();
    age(&held, 3 * DAYS, w.now);
    // A fake /proc: process 4242 has its working folder there.
    let p = w.proc_root.join("4242");
    std::fs::create_dir_all(&p).unwrap();
    std::os::unix::fs::symlink(&held, p.join("cwd")).unwrap();
    let out = clean(&w.spec(&roots));
    assert!(held.is_dir() && out.paths.is_empty());
    assert!(out.kept.iter().any(|k| k.contains("a process holds it")), "{:?}", out.kept);
}

#[test]
fn another_owners_entry_and_a_path_outside_the_rows_are_never_listed() {
    let w = world();
    // No folder of the home is a row, however it is named; a root that does not exist is skipped.
    let home_cache = w.dir.path().join("home/.cache");
    std::fs::create_dir_all(home_cache.join("kagent-x")).unwrap();
    age(&home_cache.join("kagent-x"), 9 * DAYS, w.now);
    let roots = vec![w.tmp.clone(), w.dir.path().join("absent")];
    let mut spec = w.spec(&roots);
    assert!(clean(&spec).paths.is_empty() && home_cache.join("kagent-x").exists());
    // An entry the owner's uid does not own is kept (the uid of the check is another one).
    std::fs::create_dir_all(w.tmp.join("kagent-theirs")).unwrap();
    age(&w.tmp.join("kagent-theirs"), 3 * DAYS, w.now);
    spec.uid += 1;
    let out = clean(&spec);
    assert!(w.tmp.join("kagent-theirs").exists() && out.kept.iter().any(|k| k.contains("not the owner's")), "{:?}", out.kept);
}
