//! The folder's mark and the folders above it (models-folder.md sections 2 and 6, fix round S1 and S2): temporary folders only. "A
//! remount with a new device number" is the folder moved away and a new folder holding the same mark at the path; "another disk with
//! the same numbers" is the mark changed while the folder stays.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::marker::MARKER;
use super::refuse::Places;
use super::*;

fn ok() -> Places {
    Places { allow_temp: true, ..Places::default() }
}

fn me() -> Owner {
    Owner::of_this_process()
}

/// `<tmp>/models`, 0755, pinned with its mark.
fn marked() -> (tempfile::TempDir, PathBuf, Pin, String) {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("models");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    let (root, mut pin) = ModelsRoot::first_sight(&dir, &me(), &ok()).unwrap();
    assert_eq!(pin.marker, None, "a folder never marked has no mark yet");
    let id = root.mark().unwrap();
    pin.marker = Some(id.clone());
    (t, dir, pin, id)
}

fn mark_file(dir: &Path) -> PathBuf {
    dir.join("kagent").join(MARKER)
}

#[test]
fn the_mark_is_random_private_and_made_once() {
    let (_t, dir, pin, id) = marked();
    assert!(id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
    let m = std::fs::metadata(mark_file(&dir)).unwrap();
    assert_eq!(m.permissions().mode() & 0o777, 0o600);
    let root = ModelsRoot::open(&dir, &pin, &me(), &ok()).unwrap();
    assert_eq!(root.mark().unwrap(), id, "a second call reads the same mark");
    assert_eq!(root.mark_now().as_deref(), Some(id.as_str()));
    let (_t2, dir2, _, id2) = marked();
    assert_ne!(id, id2, "two folders have two marks");
    assert!(dir2.exists());
}

#[test]
fn with_a_mark_the_mark_decides_and_a_remount_with_new_numbers_stays_ready() {
    let (t, dir, pin, id) = marked();
    // The same disk mounted again: a new device number (here a new inode), the same mark.
    std::fs::rename(&dir, t.path().join("away")).unwrap();
    std::fs::create_dir_all(dir.join("kagent")).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    std::fs::write(mark_file(&dir), format!("{id}\n")).unwrap();
    assert!(ModelsRoot::open(&dir, &pin, &me(), &ok()).is_ok(), "the same folder after a remount");
    // Another disk at the path: no mark, or another mark, even if its numbers matched.
    std::fs::write(mark_file(&dir), "0123456789abcdef0123456789abcdef\n").unwrap();
    assert_eq!(ModelsRoot::open(&dir, &pin, &me(), &ok()).unwrap_err().why, Why::Changed);
    std::fs::remove_file(mark_file(&dir)).unwrap();
    assert_eq!(ModelsRoot::open(&dir, &pin, &me(), &ok()).unwrap_err().why, Why::Changed);
    // The pinned folder itself whose mark was changed is not trusted either: the mark decides, not the numbers.
    let back = t.path().join("away");
    let same = Pin { path: back.clone(), real: std::fs::canonicalize(&back).unwrap(), ..pin.clone() };
    assert!(ModelsRoot::open(&back, &same, &me(), &ok()).is_ok());
    std::fs::write(mark_file(&back), "ffffffffffffffffffffffffffffffff\n").unwrap();
    assert_eq!(ModelsRoot::open(&back, &same, &me(), &ok()).unwrap_err().why, Why::Changed);
}

#[test]
fn a_mark_that_is_a_link_or_not_a_mark_is_not_read() {
    let (t, dir, pin, id) = marked();
    let outside = t.path().join("theirs");
    std::fs::write(&outside, format!("{id}\n")).unwrap();
    std::fs::remove_file(mark_file(&dir)).unwrap();
    std::os::unix::fs::symlink(&outside, mark_file(&dir)).unwrap();
    assert_eq!(ModelsRoot::open(&dir, &pin, &me(), &ok()).unwrap_err().why, Why::Changed, "a link is never followed");
    std::fs::remove_file(mark_file(&dir)).unwrap();
    std::fs::write(mark_file(&dir), "<script>not a mark</script>").unwrap();
    assert_eq!(ModelsRoot::open(&dir, &pin, &me(), &ok()).unwrap_err().why, Why::Changed);
    // `mark` does not write over a file that is there.
    let unmarked = Pin { marker: None, ..pin };
    let root = ModelsRoot::open(&dir, &unmarked, &me(), &ok()).unwrap();
    assert!(root.mark().unwrap_err().0.contains("is not a mark of KAgent's"));
    assert_eq!(std::fs::read_to_string(mark_file(&dir)).unwrap(), "<script>not a mark</script>");
}

#[test]
fn a_pin_of_schema_1_has_no_mark_and_its_numbers_decide() {
    let (t, dir, pin, _) = marked();
    let old = format!(r#"{{"schemaVersion":1,"path":{:?},"real":{:?},"dev":{},"ino":{},"pinnedAt":"2026-12-01T00:00:00Z"}}"#, pin.path, pin.real, pin.dev, pin.ino);
    let file = t.path().join("root.json");
    std::fs::write(&file, old).unwrap();
    let loaded = Pin::load(&file).unwrap();
    assert_eq!(loaded.marker, None);
    assert!(ModelsRoot::open(&dir, &loaded, &me(), &ok()).is_ok(), "the pinned folder");
    std::fs::rename(&dir, t.path().join("away")).unwrap();
    std::fs::create_dir(&dir).unwrap();
    assert_eq!(ModelsRoot::open(&dir, &loaded, &me(), &ok()).unwrap_err().why, Why::Changed, "another folder");
    // A pin with a mark is written with it and read back.
    pin.save(&file).unwrap();
    assert_eq!(Pin::load(&file).unwrap(), pin);
}

#[test]
fn a_folder_above_that_others_can_write_makes_the_folder_unsafe_unless_it_is_sticky() {
    let t = tempfile::tempdir().unwrap();
    let above = t.path().join("shared");
    let dir = above.join("models");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    std::fs::set_permissions(&above, std::fs::Permissions::from_mode(0o777)).unwrap(); // not a program
    let e = ModelsRoot::first_sight(&dir, &me(), &ok()).unwrap_err();
    assert!(matches!(&e.why, Why::Unsafe(w) if w.contains("a folder above the models folder") && w.contains("chmod o-w") && w.contains(&*above.to_string_lossy())), "{e}");
    std::fs::set_permissions(&above, std::fs::Permissions::from_mode(0o1777)).unwrap();
    assert!(ModelsRoot::first_sight(&dir, &me(), &ok()).is_ok(), "a sticky folder: nobody else can rename what is in it");
    std::fs::set_permissions(&above, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    assert!(ModelsRoot::first_sight(&dir, &me(), &ok()).is_ok());
}
