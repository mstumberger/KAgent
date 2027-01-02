//! Restoring into an empty folder, and every refusal (backup.md section 7), with archives made by hand.

use std::collections::BTreeMap;
use std::os::unix::fs::{symlink, DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use serde_json::json;

use super::manifest::{HEAD, MANIFEST};
use super::restore::restore;
use super::tests::{Home, GO};
use super::*;

/// Path, bytes or link target, and mode of everything below `dir`.
fn tree(dir: &Path) -> BTreeMap<String, (Vec<u8>, u32)> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, (Vec<u8>, u32)>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let (p, m) = (e.path(), e.path().symlink_metadata().unwrap());
            if m.is_dir() {
                assert_eq!(m.permissions().mode() & 0o777, 0o700, "{}", p.display());
                walk(root, &p, out);
                continue;
            }
            let bytes = if m.is_symlink() { std::fs::read_link(&p).unwrap().to_string_lossy().into_owned().into_bytes() } else { std::fs::read(&p).unwrap() };
            out.insert(p.strip_prefix(root).unwrap().to_string_lossy().into_owned(), (bytes, m.permissions().mode() & 0o777));
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn to(h: &Home, file: &Path, into: &str) -> Result<restore::Restored, String> {
    restore(&h.paths, file, &h.dir.path().join(into), None, &Stop(&GO))
}

#[test]
fn what_was_saved_comes_back_as_it_was() {
    let h = Home::new();
    h.put("config/settings.json", "{\"a\":1}");
    let script = h.put("config/skills/s/run.sh", "#!/bin/sh\n");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    std::fs::File::open(&script).unwrap().set_modified(old).unwrap();
    let deep = format!("data/sessions/{}/{}/x.jsonl", "a".repeat(120), "b".repeat(120));
    h.put(&deep, "{}\n");
    h.put("data/widgets/empty.json", "");
    symlink("../settings.json", h.paths.config.join("skills/way")).unwrap();
    symlink("/somewhere/else", h.paths.config.join("skills/out")).unwrap();
    let made = h.make().unwrap();
    let r = to(&h, &made.file, "back").unwrap();
    let got = tree(&r.into);
    let want: BTreeMap<String, (Vec<u8>, u32)> = [
        ("config/settings.json", "{\"a\":1}", 0o600),
        ("config/skills/s/run.sh", "#!/bin/sh\n", 0o700),
        ("config/skills/way", "../settings.json", 0o777),
        ("config/skills/out", "/somewhere/else", 0o777),
        (deep.as_str(), "{}\n", 0o600),
        ("data/widgets/empty.json", "", 0o600),
    ]
    .into_iter()
    .map(|(p, b, m)| (p.to_string(), (b.as_bytes().to_vec(), m)))
    .collect();
    assert_eq!(got, want);
    assert_eq!(std::fs::metadata(r.into.join("config/skills/s/run.sh")).unwrap().modified().unwrap(), old);
    let said = report::restored(&r, &h.paths);
    assert!(said.contains("/somewhere/else") && said.contains("Do not let two KAgents work at once") && said.contains("mv -T"), "{said}");
    // An empty folder that is there is taken, a second time it is not empty.
    // With its mode given: under a umask of 002 a plain create_dir makes a folder the group can write, and that one is refused.
    std::fs::DirBuilder::new().mode(0o755).create(h.dir.path().join("ready")).unwrap(); // not a program
    assert!(to(&h, &made.file, "ready").is_ok());
    assert!(to(&h, &made.file, "ready").err().unwrap().contains("not an empty folder"));
}

#[test]
fn a_place_that_is_not_safe_is_refused_and_left_alone() {
    let h = Home::new();
    h.put("data/alerts.json", "[]");
    let file = h.make().unwrap().file;
    h.put("full/mine.txt", "x");
    std::fs::create_dir(h.dir.path().join("open")).unwrap();
    std::fs::set_permissions(h.dir.path().join("open"), std::fs::Permissions::from_mode(0o777)).unwrap(); // not a program
    symlink(&h.paths.data, h.dir.path().join("link")).unwrap();
    for into in ["config", "data", "data/new", "link/new", "full", "open", "full/mine.txt", "not/there/yet"] {
        assert!(to(&h, &file, into).is_err(), "{into}");
    }
    assert_eq!(std::fs::read_to_string(h.dir.path().join("full/mine.txt")).unwrap(), "x");
    assert!(!h.paths.data.join("new").exists());
}

/// One entry of an archive made by hand: its raw name, so that names the `tar` crate would refuse to write get in too.
pub(super) struct Raw {
    name: String,
    kind: tar::EntryType,
    bytes: Vec<u8>,
    link: String,
}

pub(super) fn file(name: &str, bytes: &str) -> Raw {
    Raw { name: name.into(), kind: tar::EntryType::Regular, bytes: bytes.into(), link: String::new() }
}

pub(super) fn link(name: &str, to: &str) -> Raw {
    Raw { name: name.into(), kind: tar::EntryType::Symlink, bytes: Vec::new(), link: to.into() }
}

/// A whole and well-formed backup of `entries`, its list and sums included: only what the entries are is wrong with it.
pub(super) fn archive(h: &Home, format: u32, entries: &[Raw]) -> PathBuf {
    archive_saying(h, format, entries, |_| {})
}

/// `archive`, with its list changed by `change` before it is written: a list that says other than the entries.
pub(super) fn archive_saying(h: &Home, format: u32, entries: &[Raw], change: impl FnOnce(&mut serde_json::Value)) -> PathBuf {
    use sha2::Digest;
    let head = json!({"format": format, "version": "0", "commit": "x", "createdAt": "2026-12-30T00:00:00Z", "withKeys": false});
    let files: Vec<_> = entries
        .iter()
        .map(|e| {
            if e.kind == tar::EntryType::Symlink {
                return json!({"path": e.name, "kind": "link", "size": 0, "mode": 511, "sha256": "", "target": e.link});
            }
            json!({"path": e.name, "kind": "file", "size": e.bytes.len(), "mode": 0o4777, "sha256": write::hex(sha2::Sha256::digest(&e.bytes))})
        })
        .collect();
    let mut list = head.clone();
    list["files"] = json!(files);
    change(&mut list);
    let mut t = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    let first = [file(HEAD, &head.to_string())];
    let last = [file(MANIFEST, &list.to_string())];
    for e in first.iter().chain(entries).chain(&last) {
        let mut one = tar::Header::new_gnu();
        one.as_old_mut().name[..e.name.len()].copy_from_slice(e.name.as_bytes());
        one.as_old_mut().linkname[..e.link.len()].copy_from_slice(e.link.as_bytes());
        one.set_entry_type(e.kind);
        one.set_size(e.bytes.len() as u64);
        one.set_mode(0o4777);
        one.set_mtime(1);
        one.set_cksum();
        t.append(&one, e.bytes.as_slice()).unwrap();
    }
    let out = h.dir.path().join("hostile.tar.gz");
    std::fs::write(&out, t.into_inner().unwrap().finish().unwrap()).unwrap();
    out
}

#[test]
fn a_hostile_archive_writes_nothing() {
    let h = Home::new();
    let outside = h.dir.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    let away = outside.display().to_string();
    let hard = |name: &str, kind| Raw { name: name.into(), kind, bytes: Vec::new(), link: "config/a".into() };
    let long = Raw { name: "././@LongLink".into(), kind: tar::EntryType::GNULongName, bytes: vec![b'a'; 1 << 20], link: String::new() };
    let cases: Vec<(&str, u32, Vec<Raw>)> = vec![
        ("a newer format", 3, vec![file("config/a", "x")]),
        ("no format", 0, vec![file("config/a", "x")]),
        ("an absolute path", 1, vec![file("/tmp/kagent-hostile", "x")]),
        ("a way up", 1, vec![file("config/../../outside/x", "x")]),
        ("a way up at the end", 1, vec![file("config/..", "x")]),
        ("a dot", 1, vec![file("config/./a", "x")]),
        ("two slashes", 1, vec![file("config//a", "x")]),
        ("another place", 1, vec![file("outside/x", "x")]),
        ("the folder itself", 1, vec![link("config", &away)]),
        ("a line break", 1, vec![file("config/a\nb", "x")]),
        ("twice", 1, vec![file("config/a", "x"), file("config/a", "y")]),
        ("through a link", 1, vec![link("config/way", &away), file("config/way/x", "x")]),
        ("through a link that comes later", 1, vec![file("config/way/x", "x"), link("config/way", &away)]),
        ("below a file", 1, vec![file("config/a", "x"), file("config/a/b", "x")]),
        ("a hard link", 1, vec![file("config/a", "x"), hard("config/b", tar::EntryType::Link)]),
        ("a device", 1, vec![hard("config/b", tar::EntryType::Char)]),
        ("a pipe", 1, vec![hard("config/b", tar::EntryType::Fifo)]),
        ("a folder entry", 1, vec![hard("config/b", tar::EntryType::Directory)]),
        ("a name of a megabyte", 1, vec![long, file("config/a", "x")]),
    ];
    for (what, format, entries) in cases {
        let bad = archive(&h, format, &entries);
        assert!(to(&h, &bad, "back").is_err(), "{what}");
        assert!(!h.dir.path().join("back").exists(), "{what}: something was written");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "{what}");
    }
    // The same builder with nothing wrong, so that the refusals above are for their reasons; the set-user-id bit goes.
    let good = archive(&h, 1, &[file("config/a", "x"), link("config/way", &away)]);
    let r = to(&h, &good, "back").unwrap();
    assert_eq!(tree(&r.into)["config/a"], (b"x".to_vec(), 0o700));
}

#[test]
fn a_damaged_file_and_a_stop_leave_nothing() {
    let h = Home::new();
    h.put("data/alerts.json", &"[1]".repeat(9000));
    let file = h.make().unwrap().file;
    let mut b = std::fs::read(&file).unwrap();
    let at = b.len() / 2;
    b[at] ^= 0x55;
    let bad = h.dir.path().join("bad.tar.gz");
    std::fs::write(&bad, b).unwrap();
    assert!(to(&h, &bad, "back").is_err());
    let halt = AtomicBool::new(true);
    assert!(restore(&h.paths, &file, &h.dir.path().join("back"), None, &Stop(&halt)).is_err());
    assert!(to(&h, &h.put("text.tar.gz", "no archive"), "back").is_err());
    assert!(!h.dir.path().join("back").exists());
}

#[test]
fn the_words_of_restore() {
    let p = |t: &str| parse(&t.split_whitespace().map(String::from).collect::<Vec<_>>());
    assert_eq!(p("restore f --into d"), Ok(Asked::Restore { file: "f".into(), into: "d".into() }));
    for bad in ["restore f", "restore --into d", "restore f g --into d", "restore f --into d --to x", "restore f --into d --dry-run", "--into d", "list --into d"] {
        assert!(p(bad).is_err(), "{bad}");
    }
}
