//! The guard (`models-folder.md` sections 2, 3 and 6): temporary folders only. "Unmounted" is a missing folder, "another disk" a folder
//! with another inode at the path, or the folder replaced by a link.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::refuse::{refused, Places};
use super::*;

/// The owner as the daemon sees it (with its private group, when it has one).
fn me() -> Owner {
    Owner::of_this_process()
}

/// Where the tests' folders are: a temporary folder, which the setting itself refuses.
fn ok() -> Places {
    Places { allow_temp: true, ..Places::default() }
}

/// The owner with no private group: a group that can write is refused.
fn shared() -> Owner {
    Owner { uid: crate::sandbox::grants::uid(), private_gid: None }
}

/// A models folder `<tmp>/models` with `a/b/m.gguf`, open and pinned.
fn root() -> (tempfile::TempDir, PathBuf, ModelsRoot, Pin) {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("models");
    std::fs::create_dir_all(dir.join("a/b")).unwrap();
    std::fs::write(dir.join("a/b/m.gguf"), b"GGUF").unwrap();
    // Modes of their own, whatever the umask of the machine running the tests.
    for (p, m) in [(dir.clone(), 0o755), (dir.join("a"), 0o755), (dir.join("a/b"), 0o755), (dir.join("a/b/m.gguf"), 0o644)] {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    }
    let (r, pin) = ModelsRoot::first_sight(&dir, &me(), &ok()).unwrap();
    (t, dir, r, pin)
}

fn why(r: Result<Admitted, Refused>) -> String {
    r.expect_err("refused").0
}

#[test]
fn a_file_inside_is_admitted_with_its_real_path_and_its_open_handle() {
    let (_t, dir, r, _) = root();
    let a = r.admit(&dir.join("a/b/m.gguf"), Want::File).unwrap();
    assert_eq!(a.real, std::fs::canonicalize(dir.join("a/b/m.gguf")).unwrap());
    let m = a.handle.metadata().unwrap();
    assert_eq!((m.dev(), m.ino()), (a.dev, a.ino), "the handle is the file that was checked");
    assert!(!a.own);
    assert!(r.admit(&dir.join("a"), Want::Folder).is_ok());
    assert!(why(r.admit(&dir.join("a"), Want::File)).contains("is not a regular file"));
    assert!(why(r.admit(&dir.join("a/b/m.gguf"), Want::Folder)).contains("is not a folder"));
}

#[test]
fn a_link_out_of_the_folder_is_refused() {
    let (t, dir, r, _) = root();
    let outside = t.path().join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("x.gguf"), b"GGUF").unwrap();
    // A folder that is a link out, and a last part that is a link out.
    std::os::unix::fs::symlink(&outside, dir.join("out")).unwrap();
    std::os::unix::fs::symlink(outside.join("x.gguf"), dir.join("a/b/trailing.gguf")).unwrap();
    for p in [dir.join("out/x.gguf"), dir.join("a/b/trailing.gguf")] {
        let w = why(r.admit(&p, Want::File));
        assert!(w.contains("outside the folder") && w.contains("only files inside the models folder"), "{w}");
    }
    assert!(why(r.admit(&outside.join("x.gguf"), Want::File)).contains("is outside the folder"), "a path written outside");
}

#[test]
fn a_link_inside_the_folder_is_followed_and_the_real_path_returned() {
    let (_t, dir, r, _) = root();
    std::os::unix::fs::symlink(dir.join("a/b/m.gguf"), dir.join("a/alias.gguf")).unwrap();
    std::os::unix::fs::symlink(dir.join("a/b"), dir.join("snap")).unwrap();
    assert_eq!(r.admit(&dir.join("a/alias.gguf"), Want::File).unwrap().real, std::fs::canonicalize(dir.join("a/b/m.gguf")).unwrap());
    assert_eq!(r.admit(&dir.join("snap/m.gguf"), Want::File).unwrap().real, std::fs::canonicalize(dir.join("a/b/m.gguf")).unwrap());
}

#[test]
fn dot_dot_and_a_relative_path_are_refused() {
    let (_t, dir, r, _) = root();
    assert!(why(r.admit(&dir.join("a/../a/b/m.gguf"), Want::File)).contains(".. or . part"));
    assert!(why(r.admit(Path::new("a/b/m.gguf"), Want::File)).contains("not an absolute path"));
    assert!(r.destination(&dir.join("a/../../x.gguf")).unwrap_err().0.contains(".. or . part"));
    assert!(r.destination(Path::new("x.gguf")).unwrap_err().0.contains("not an absolute path"));
}

#[test]
fn a_folder_swapped_for_a_link_after_the_resolve_is_refused_by_the_walk() {
    let (t, dir, r, _) = root();
    let real = std::fs::canonicalize(dir.join("a/b/m.gguf")).unwrap();
    // The resolve saw a folder; then `a/b` became a link to a copy outside. The walk opens each name without following a link.
    let outside = t.path().join("evil");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("m.gguf"), b"EVIL").unwrap();
    std::fs::rename(dir.join("a/b"), t.path().join("old-b")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("a/b")).unwrap();
    let rel = real.strip_prefix(r.real()).unwrap();
    let w = r.walk_resolved(&real, rel, &real, Want::File).unwrap_err().0;
    assert!(w.contains("is a link that changed while it was checked"), "{w}");
}

#[test]
fn the_root_swapped_after_open_is_changed_and_nothing_is_admitted() {
    let (t, dir, r, pin) = root();
    std::fs::rename(&dir, t.path().join("moved")).unwrap();
    std::fs::create_dir_all(dir.join("a/b")).unwrap();
    std::fs::write(dir.join("a/b/m.gguf"), b"GGUF").unwrap();
    let w = why(r.admit(&dir.join("a/b/m.gguf"), Want::File));
    assert!(w.contains("it is not the folder you chose"), "{w}");
    assert_eq!(ModelsRoot::open(&dir, &pin, &me(), &ok()).unwrap_err().why, Why::Changed, "an empty folder at the mount point is not the pinned one");
}

#[test]
fn the_folder_unmounted_is_missing_and_nothing_is_created() {
    let (t, dir, _r, pin) = root();
    std::fs::rename(&dir, t.path().join("gone")).unwrap();
    let u = ModelsRoot::open(&dir, &pin, &me(), &ok()).unwrap_err();
    assert_eq!(u.why, Why::Missing);
    assert_eq!(u.to_string(), format!("The models folder {} is not available (nothing is there: is its disk mounted?): no model is loaded and nothing is downloaded.", dir.display()));
    assert_eq!(ModelsRoot::first_sight(&dir, &me(), &ok()).unwrap_err().why, Why::Missing);
    assert!(!dir.exists(), "nothing made the folder");
}

#[test]
fn the_folder_replaced_by_a_link_is_changed() {
    let (t, dir, _r, pin) = root();
    let other = t.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::rename(&dir, t.path().join("was")).unwrap();
    std::os::unix::fs::symlink(&other, &dir).unwrap();
    assert_eq!(ModelsRoot::open(&dir, &pin, &me(), &ok()).unwrap_err().why, Why::Changed);
    std::fs::remove_file(&dir).unwrap();
    std::fs::write(&dir, b"a file").unwrap();
    assert_eq!(ModelsRoot::open(&dir, &pin, &me(), &ok()).unwrap_err().why, Why::Changed, "a file at the path");
}

#[test]
fn an_empty_folder_at_the_mount_point_is_changed() {
    let (t, dir, _r, pin) = root();
    std::fs::rename(&dir, t.path().join("unmounted")).unwrap();
    std::fs::create_dir(&dir).unwrap();
    let u = ModelsRoot::open(&dir, &pin, &me(), &ok()).unwrap_err();
    assert_eq!(u.why, Why::Changed);
    assert!(u.to_string().contains("(it is not the folder you chose)"), "{u}");
    // A pin of another path does not count either.
    let other = Pin { path: t.path().join("x"), ..pin };
    assert_eq!(ModelsRoot::open(&dir, &other, &me(), &ok()).unwrap_err().why, Why::Changed);
}

#[test]
fn a_file_others_can_write_is_refused_with_the_chmod_sentence() {
    let (_t, dir, r, _) = root();
    let f = dir.join("a/b/m.gguf");
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o646)).unwrap();
    let w = why(r.admit(&f, Want::File));
    assert!(w.contains("can be written by other users; run: chmod o-w"), "{w}");
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::set_permissions(dir.join("a"), std::fs::Permissions::from_mode(0o757)).unwrap(); // not a program
    assert!(why(r.admit(&f, Want::File)).contains("chmod o-w"), "a folder on the way counts");
    std::fs::set_permissions(dir.join("a"), std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    assert!(r.admit(&f, Want::File).is_ok());
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap(); // not a program
    let u = ModelsRoot::first_sight(&dir, &me(), &ok()).unwrap_err();
    assert!(matches!(&u.why, Why::Unsafe(w) if w.contains("chmod")), "{u}");
}

#[test]
fn a_private_group_may_write() {
    let (_t, dir, _r, pin) = root();
    let gid = std::fs::metadata(&dir).unwrap().gid();
    for p in [dir.clone(), dir.join("a"), dir.join("a/b"), dir.join("a/b/m.gguf")] {
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o775)).unwrap(); // not a program
    }
    let private = Owner { private_gid: Some(gid), ..shared() };
    let r = ModelsRoot::open(&dir, &pin, &private, &ok()).unwrap();
    assert!(r.admit(&dir.join("a/b/m.gguf"), Want::File).is_ok());
    let w = ModelsRoot::open(&dir, &pin, &shared(), &ok()).unwrap_err();
    assert!(matches!(&w.why, Why::Unsafe(s) if s.contains("chmod g-w")), "a group that is not private: {w}");
}

#[test]
fn a_destination_makes_folders_only_below_the_root_and_never_through_a_link() {
    let (t, dir, r, pin) = root();
    let d = r.destination(&dir.join("kagent/hf/new/repo/x.gguf")).unwrap();
    assert_eq!(d, r.real().join("kagent/hf/new/repo/x.gguf"));
    assert!(dir.join("kagent/hf/new/repo").is_dir() && !d.exists(), "the folders, not the file");
    assert_eq!(std::fs::metadata(dir.join("kagent/hf/new")).unwrap().permissions().mode() & 0o777, 0o700);
    std::fs::write(dir.join("kagent/hf/new/repo/x.gguf"), b"GGUF").unwrap();
    assert!(r.destination(&dir.join("kagent/hf/new/repo/x.gguf")).is_ok(), "an existing regular file of KAgent's may be replaced by its download");
    let outside = t.path().join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("kagent/lnk")).unwrap();
    assert!(r.destination(&dir.join("kagent/lnk/x.gguf")).unwrap_err().0.contains("is a link"), "a folder that is a link");
    std::os::unix::fs::symlink(outside.join("y"), dir.join("kagent/y.gguf")).unwrap();
    assert!(r.destination(&dir.join("kagent/y.gguf")).unwrap_err().0.contains("is a link"), "a last part that is a link");
    assert!(r.destination(&t.path().join("x.gguf")).unwrap_err().0.contains("outside the folder"));
    assert!(!outside.join("x.gguf").exists() && std::fs::read_dir(&outside).unwrap().count() == 0, "nothing was written outside");
    // Unmounted: the root is never made again by a write.
    std::fs::rename(&dir, t.path().join("gone")).unwrap();
    assert!(r.destination(&dir.join("kagent/z/x.gguf")).unwrap_err().0.contains("is not available"));
    assert!(!dir.exists() && !t.path().join("gone/kagent/z").exists(), "nothing was made, not even inside the held folder");
    assert!(ModelsRoot::open(&dir, &pin, &me(), &ok()).is_err());
}

#[test]
fn nothing_is_written_outside_kagent_in_a_shared_folder() {
    let (_t, dir, r, _) = root();
    for p in ["other/x.gguf", "a/b/m.gguf", "a/b/new.gguf", "x.gguf", "kagentx/y.gguf"] {
        let why = r.destination(&dir.join(p)).unwrap_err().0;
        assert!(why.contains("KAgent writes only under"), "{p}: {why}");
    }
    assert!(!dir.join("other").exists() && !dir.join("kagentx").exists(), "no folder was made");
    assert_eq!(std::fs::read(dir.join("a/b/m.gguf")).unwrap(), b"GGUF", "another program's file is as it was");
}

#[test]
fn the_walk_reads_own_folders_and_foreign_entries_with_caps() {
    use super::scan::{walk_root, walk_root_with, OWN};
    let (_t, dir, _r, _) = root();
    let w = |p: &str| {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, b"x").unwrap();
    };
    for p in ["kagent/hf/au/re/m.gguf", "kagent/from-ollama/s/s.gguf", "kagent/trained/t-v1/t-v1.gguf", "kagent/stray/z.gguf", "unsloth/au/m2.gguf", ".hidden/h.gguf", "top.gguf", "unsloth/a/b/c/d/lost.gguf"] {
        w(p);
    }
    std::os::unix::fs::symlink(dir.join("unsloth"), dir.join("lnk")).unwrap();
    let got = walk_root(&dir, &|p| p.extension().is_some_and(|e| e == "gguf"));
    let rel: Vec<(String, bool)> = got.files.iter().map(|(p, o)| (p.strip_prefix(&dir).unwrap().display().to_string(), *o)).collect();
    assert_eq!(rel, vec![("kagent/hf/au/re/m.gguf".into(), true), ("kagent/from-ollama/s/s.gguf".into(), true), ("kagent/trained/t-v1/t-v1.gguf".into(), true), ("a/b/m.gguf".into(), false), ("top.gguf".into(), false), ("unsloth/au/m2.gguf".into(), false)], "{rel:?}");
    assert!(!got.cut && OWN == "kagent");
    let cut = walk_root_with(&dir, &|p| p.extension().is_some_and(|e| e == "gguf"), 3, super::scan::TIME_CAP);
    assert!(cut.cut && cut.entries == 3, "the entry cap stops the walk: {cut:?}");
    let late = walk_root_with(&dir, &|_| true, 1_000, std::time::Duration::ZERO);
    assert!(late.cut && late.files.is_empty(), "the time cap stops it before anything");
}

#[test]
fn kagents_own_folder_is_made_under_kagent() {
    let (_t, dir, r, _) = root();
    let own = r.own(Path::new("hf/a/b")).unwrap();
    assert_eq!(own, r.real().join("kagent/hf/a/b"));
    assert!(dir.join("kagent/hf/a/b").is_dir());
    std::fs::write(own.join("f.gguf"), b"GGUF").unwrap();
    assert!(r.admit(&own.join("f.gguf"), Want::File).unwrap().own);
    assert!(r.own(Path::new("../x")).is_err() && r.own(Path::new("/x")).is_err());
}

#[test]
fn the_pin_round_trips_privately() {
    let (t, _dir, _r, pin) = root();
    let f = t.path().join("data/models/root.json");
    pin.save(&f).unwrap();
    assert_eq!(Pin::load(&f), Some(pin));
    assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
    std::fs::write(&f, b"{ not json").unwrap();
    assert_eq!(Pin::load(&f), None);
}

#[test]
fn the_default_is_made_only_inside_an_existing_home() {
    let t = tempfile::tempdir().unwrap();
    ModelsRoot::make_default(&t.path().join("models")).unwrap();
    assert_eq!(std::fs::metadata(t.path().join("models")).unwrap().permissions().mode() & 0o777, 0o700);
    ModelsRoot::make_default(&t.path().join("models")).unwrap();
    assert!(ModelsRoot::make_default(&t.path().join("no-home/models")).is_err(), "the parent is never made");
}

#[test]
fn the_refused_values() {
    let places = Places {
        home: Some("/home/me".into()),
        user: Some("me".into()),
        kagent: vec!["/home/me/.config/kagent".into(), "/home/me/.local/share/kagent".into()],
        source: Some("/home/me/src/KAgent".into()),
        deny: vec!["/home/me/.ssh".into(), "/home/me/.config".into()],
        allow_temp: false,
    };
    for bad in ["/", "/home", "/home/me", "/tmp", "/tmp/m", "/var/tmp/m", "/dev/shm/m", "/usr/x", "/etc", "/var/lib/m", "/opt/m", "/root/m", "/boot", "/run", "/run/x", "/run/media/other/disk", "/run/media/me", "/run/user/1000/m", "/home/me/.local/share/kagent/models", "/home/me/.local/share", "/home/me/src/KAgent/models", "/home/me/.ssh/m", "/home/me/.config/x"] {
        assert!(refused(Path::new(bad), &places).is_some(), "{bad}");
    }
    for ok in ["/home/me/models", "/run/media/me/root2/models", "/run/media/me/root2", "/data/models", "/home/me/src/other", "/mnt/disk/models"] {
        assert_eq!(refused(Path::new(ok), &places), None, "{ok}");
    }
    assert!(refused(Path::new("/tmp/m"), &places).unwrap().contains("temporary folder"));
    assert!(refused(Path::new("/run/media/other/d"), &places).unwrap().contains("only a disk the desktop mounted"));
    assert!(refused(Path::new("/run/media/me/d"), &Places { user: None, ..places.clone() }).is_some(), "no user name: nothing under /run");
}

#[test]
fn a_refused_value_that_got_into_the_file_is_refused_at_use() {
    let (_t, dir, _r, pin) = root();
    // The folder is fine on disk and pinned, but the path is one the setting refuses (here: KAgent's own data folder, by hand).
    let places = Places { allow_temp: true, kagent: vec![dir.clone()], ..Places::default() };
    let u = ModelsRoot::open(&dir, &pin, &me(), &places).unwrap_err();
    assert!(matches!(&u.why, Why::Unsafe(s) if s.contains("KAgent's own folder")), "{u}");
    assert_eq!(ModelsRoot::first_sight(&dir, &me(), &places).unwrap_err().state(), "unsafe");
    // Without that place it opens: the refusal is the check, not the folder.
    assert!(ModelsRoot::open(&dir, &pin, &me(), &ok()).is_ok());
    // A temporary folder is refused when the places say so (the daemon's real ones do).
    let real = Places { allow_temp: false, ..Places::default() };
    assert!(matches!(ModelsRoot::open(&dir, &pin, &me(), &real).unwrap_err().why, Why::Unsafe(s) if s.contains("temporary folder")));
}
