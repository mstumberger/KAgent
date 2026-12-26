//! The duplicate search (models-folder.md section 7): temporary folders only; nothing on disk changes.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::dupes::{search, search_with, Progress, Report, Root};
use crate::fsperm::Owner;
use crate::models_folder::refuse::Places;
use crate::models_folder::ModelsRoot;

fn folder() -> (tempfile::TempDir, PathBuf, ModelsRoot) {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("models");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    let places = Places { allow_temp: true, ..Places::default() };
    let (r, _) = ModelsRoot::first_sight(&dir, &Owner::of_this_process(), &places).unwrap();
    (t, dir, r)
}

fn put(dir: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, bytes).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    p
}

fn run(r: &ModelsRoot) -> Report {
    search(vec![Root::Ready(r.clone())], &Progress::default())
}

/// Every path under `dir` with its kind, size and bytes: a search must leave this exactly as it was.
fn tree(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    fn go(d: &Path, out: &mut Vec<(PathBuf, String)>) {
        let mut es: Vec<_> = std::fs::read_dir(d).unwrap().flatten().collect();
        es.sort_by_key(|e| e.file_name());
        for e in es {
            let p = e.path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                out.push((p.clone(), "dir".into()));
                go(&p, out);
            } else if m.file_type().is_symlink() {
                out.push((p.clone(), format!("link {:?}", std::fs::read_link(&p).unwrap())));
            } else {
                use std::os::unix::fs::MetadataExt;
                out.push((p.clone(), format!("file {} {} {:?}", m.ino(), m.nlink(), std::fs::read(&p).unwrap())));
            }
        }
    }
    go(dir, &mut out);
    out
}

#[test]
fn same_size_different_hash_is_not_a_duplicate() {
    let (_t, dir, r) = folder();
    put(&dir, "a/m.gguf", b"aaaaaaaa");
    put(&dir, "b/m.gguf", b"bbbbbbbb");
    let rep = run(&r);
    assert!(rep.groups.is_empty() && rep.linked.is_empty() && rep.wasted_bytes == 0, "{rep:?}");
    assert_eq!(rep.files, 2);
}

#[test]
fn equal_bytes_are_a_group_and_count_the_waste() {
    let (_t, dir, r) = folder();
    put(&dir, "a/m.gguf", b"same bytes");
    put(&dir, "kagent/hf/x/m.gguf", b"same bytes");
    put(&dir, "c/m.gguf", b"same bytes");
    put(&dir, "c/other.gguf", b"different!");
    put(&dir, "c/notes.txt", b"same bytes");
    let rep = run(&r);
    assert_eq!(rep.groups.len(), 1, "{rep:?}");
    let g = &rep.groups[0];
    assert_eq!((g.size_bytes, g.copies.len(), g.wasted_bytes), (10, 3, 20));
    assert_eq!(rep.wasted_bytes, 20);
    assert!(g.copies.iter().any(|c| c.names[0].own) && g.copies.iter().any(|c| !c.names[0].own), "tagged KAgent's or foreign");
    assert_eq!(g.sha256.len(), 64);
}

#[test]
fn hard_links_are_one_file() {
    let (_t, dir, r) = folder();
    let a = put(&dir, "a/m.gguf", b"linked bytes");
    std::fs::hard_link(&a, dir.join("a/m2.gguf")).unwrap();
    let rep = run(&r);
    assert!(rep.groups.is_empty(), "two names of one inode are not waste: {rep:?}");
    assert_eq!(rep.wasted_bytes, 0);
    assert_eq!(rep.linked.len(), 1);
    assert_eq!(rep.linked[0].names.len(), 2);
    // Plus a real second copy: the group counts two files (the linked pair is ONE), and waste is one file's size.
    put(&dir, "b/m.gguf", b"linked bytes");
    let rep = run(&r);
    assert_eq!(rep.groups.len(), 1);
    assert_eq!((rep.groups[0].copies.len(), rep.wasted_bytes), (2, 12));
    assert!(rep.groups[0].copies.iter().any(|c| c.names.len() == 2));
    assert!(rep.linked.is_empty(), "a linked pair inside a group is shown there");
}

#[test]
fn a_symlink_is_not_followed() {
    let (t, dir, r) = folder();
    let outside = t.path().join("outside");
    put(&outside, "x.gguf", b"same bytes");
    put(&dir, "a/m.gguf", b"same bytes");
    std::os::unix::fs::symlink(outside.join("x.gguf"), dir.join("a/link.gguf")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("out")).unwrap();
    let rep = run(&r);
    assert_eq!(rep.files, 1, "neither the link to a file nor the link to a folder is read: {rep:?}");
    assert!(rep.groups.is_empty());
}

#[test]
fn an_unready_root_is_skipped_with_its_reason() {
    let (t, dir, r) = folder();
    put(&dir, "a/m.gguf", b"x");
    let gone = Root::Unavailable { path: "/run/media/x/models".into(), reason: "the disk is not mounted".into() };
    let rep = search(vec![gone], &Progress::default());
    assert_eq!((rep.skipped.len(), rep.files), (1, 0));
    assert_eq!(rep.skipped[0].reason, "the disk is not mounted");
    // A root that stopped being the pinned folder after it was opened is skipped, not searched.
    std::fs::rename(&dir, t.path().join("moved")).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let rep = run(&r);
    assert_eq!((rep.skipped.len(), rep.files), (1, 0), "{rep:?}");
    assert!(rep.skipped[0].reason.contains("not available"), "{:?}", rep.skipped);
}

#[test]
fn a_file_that_vanishes_or_changes_is_left_out_with_a_note() {
    let (_t, dir, r) = folder();
    put(&dir, "a/m.gguf", b"same bytes");
    let b = put(&dir, "b/m.gguf", b"same bytes");
    put(&dir, "c/m.gguf", b"same bytes");
    // `b` is removed just before it is read (a vanished file), `c` is rewritten with other bytes of the same size (a changed file).
    let rep = search_with(vec![Root::Ready(r)], &Progress::default(), &|p| {
        if p.ends_with("b/m.gguf") {
            std::fs::remove_file(&b).unwrap();
        }
        if p.ends_with("c/m.gguf") {
            std::fs::remove_file(p).unwrap();
            put(&dir, "c/m.gguf", b"other byte");
        }
    });
    assert_eq!(rep.notes.len(), 2, "{:?}", rep.notes);
    assert!(rep.notes.iter().all(|n| n.contains("was left out")), "{:?}", rep.notes);
    assert!(rep.groups.is_empty(), "one file is left: no group");
}

#[test]
fn nothing_on_disk_changed_after_the_search() {
    let (_t, dir, r) = folder();
    let a = put(&dir, "a/m.gguf", b"same bytes");
    put(&dir, "b/m.gguf", b"same bytes");
    put(&dir, "kagent/hf/m.gguf", b"same bytes");
    std::fs::hard_link(&a, dir.join("a/again.gguf")).unwrap();
    std::os::unix::fs::symlink(&a, dir.join("a/link.gguf")).unwrap();
    let before = tree(&dir);
    let rep = run(&r);
    assert_eq!(rep.groups.len(), 1);
    assert_eq!(tree(&dir), before, "the searched folder is name for name and byte for byte the same");
}

#[test]
fn a_cancel_stops_within_a_chunk_and_the_result_says_so() {
    let (_t, dir, r) = folder();
    put(&dir, "a/m.gguf", &vec![7u8; 3 << 20]);
    put(&dir, "b/m.gguf", &vec![7u8; 3 << 20]);
    let p = Progress::default();
    p.cancel.store(true, Ordering::Relaxed);
    let rep = search(vec![Root::Ready(r)], &p);
    assert!(rep.cancelled && rep.groups.is_empty());
    assert_eq!(p.done_bytes.load(Ordering::Relaxed), 0, "no chunk was read after the cancel");
}

#[test]
fn progress_counts_the_bytes_to_hash_and_the_bytes_done() {
    let (_t, dir, r) = folder();
    put(&dir, "a/m.gguf", &vec![1u8; 2 << 20]);
    put(&dir, "b/m.gguf", &vec![1u8; 2 << 20]);
    put(&dir, "c/alone.gguf", b"unique size");
    let p = Progress::default();
    let rep = search(vec![Root::Ready(r)], &p);
    assert_eq!(rep.groups.len(), 1);
    assert_eq!(p.total_bytes.load(Ordering::Relaxed), 4 << 20, "only files whose size occurs twice are read");
    assert_eq!(p.done_bytes.load(Ordering::Relaxed), 4 << 20);
}

#[test]
fn the_report_offers_no_action() {
    let (_t, dir, r) = folder();
    put(&dir, "a/m.gguf", b"same bytes");
    put(&dir, "b/m.gguf", b"same bytes");
    let v = serde_json::to_value(run(&r)).unwrap();
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["cancelled", "files", "groups", "linked", "notes", "skipped", "wastedBytes"], "data only: no id to remove, no action");
    assert!(!v.to_string().contains("listOnly") && !v.to_string().to_lowercase().contains("remove"));
}
