//! Files made available by hard link (local-models.md section 13D.3 step 3; security work), on temporary folders: a link is the blob's
//! inode, a refused link is copied only by `copy_one`, a wrong hash and a swapped temp leave nothing, the target folder must be inside
//! the models folder, cancel stops between chunks, and Ollama's store is byte-identical after all of it.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use super::fake_store::{gguf, FakeStore};
use super::files::{self, Fail, How, Io};
use super::store::Blob;

struct T {
    _d: tempfile::TempDir,
    store: FakeStore,
    models: PathBuf,
    blob: Blob,
}

fn setup() -> T {
    let d = tempfile::tempdir().unwrap();
    let store = FakeStore::new(d.path());
    let bytes = gguf("qwen2", "a model", true, None);
    let hex = store.blob(&bytes);
    let models = d.path().join("models");
    std::fs::create_dir_all(&models).unwrap();
    T { blob: Blob { hex, size: bytes.len() as u64 }, store, models, _d: d }
}

fn io<'a>(cancel: &'a AtomicBool, link: fn(&Path, &Path) -> std::io::Result<()>) -> Io<'a> {
    Io { cancel, progress: &|_| {}, link }
}

fn exdev(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from_raw_os_error(18))
}

fn eperm(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from_raw_os_error(1))
}

/// A link that puts another file where the link goes (the race the inode check closes).
fn swapped(_: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::write(dst, gguf("qwen2", "a model", true, None))
}

/// A link that puts a symbolic link to the blob there.
fn symlinked(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(src, dst)
}

fn leftovers(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in walkdir(dir) {
        let n = e.to_string_lossy().into_owned();
        if n.ends_with(".migrating") || n.ends_with(".gguf") {
            out.push(n);
        }
    }
    out
}

fn walkdir(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                out.extend(walkdir(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

#[test]
fn a_link_is_the_blobs_own_inode_and_the_store_is_unchanged() {
    let t = setup();
    let before = t.store.snapshot();
    let target = t.models.join("from-ollama/m/m.gguf");
    let stop = AtomicBool::new(false);
    let blobs = std::fs::canonicalize(t.store.blobs()).unwrap();
    let placed = files::link_one(&blobs, &t.blob, &target, &t.models, &io(&stop, files::hard_link)).unwrap();
    let (b, m) = (std::fs::metadata(t.blob.path(&blobs)).unwrap(), std::fs::symlink_metadata(&target).unwrap());
    assert_eq!((placed.dev, placed.ino, placed.how), (b.dev(), b.ino(), How::Link));
    assert_eq!((m.ino(), m.nlink(), m.file_type().is_file()), (b.ino(), 2, true), "one inode, two names");
    assert!(!files::temp_of(&target).exists());
    // The snapshot compares names, sizes, inodes, mtimes and bytes: a link changes the blob's link count only, which is not compared
    // (it is the inode's, not the folder's), and nothing in the store was written, renamed or removed.
    assert_eq!(t.store.snapshot(), before);
    // A second link to the same target is refused: nothing is replaced.
    assert!(matches!(files::link_one(&blobs, &t.blob, &target, &t.models, &io(&stop, files::hard_link)), Err(Fail::Bad(m)) if m.contains("already there")));
}

#[test]
fn another_file_system_or_a_refused_link_says_no_link_and_a_copy_is_the_same_bytes() {
    let t = setup();
    let before = t.store.snapshot();
    let stop = AtomicBool::new(false);
    let blobs = std::fs::canonicalize(t.store.blobs()).unwrap();
    let target = t.models.join("from-ollama/m/m.gguf");
    assert!(matches!(files::link_one(&blobs, &t.blob, &target, &t.models, &io(&stop, exdev)), Err(Fail::NoLink(m)) if m.contains("another file system")));
    assert!(matches!(files::link_one(&blobs, &t.blob, &target, &t.models, &io(&stop, eperm)), Err(Fail::NoLink(m)) if m.contains("protected_hardlinks")));
    assert!(leftovers(&t.models).is_empty(), "no temp and no target: {:?}", leftovers(&t.models));
    let placed = files::copy_one(&blobs, &t.blob, &target, &t.models, &io(&stop, exdev)).unwrap();
    assert_eq!(placed.how, How::Copy);
    assert_eq!(std::fs::read(&target).unwrap(), std::fs::read(t.blob.path(&blobs)).unwrap());
    assert_ne!(std::fs::metadata(&target).unwrap().ino(), std::fs::metadata(t.blob.path(&blobs)).unwrap().ino(), "a copy is a file of its own");
    assert_eq!(placed.ino, std::fs::metadata(&target).unwrap().ino());
    assert_eq!(t.store.snapshot(), before);
}

#[test]
fn a_blob_that_does_not_hash_to_its_name_is_neither_linked_nor_copied() {
    let t = setup();
    let blobs = std::fs::canonicalize(t.store.blobs()).unwrap();
    // Same size, other bytes: damaged after the pull.
    let mut bytes = std::fs::read(t.blob.path(&blobs)).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(t.blob.path(&blobs), &bytes).unwrap();
    let stop = AtomicBool::new(false);
    let target = t.models.join("from-ollama/m/m.gguf");
    for r in [files::link_one(&blobs, &t.blob, &target, &t.models, &io(&stop, files::hard_link)), files::copy_one(&blobs, &t.blob, &target, &t.models, &io(&stop, exdev))] {
        assert!(matches!(&r, Err(Fail::Bad(m)) if m.contains("does not hash to its name")), "{r:?}");
    }
    assert!(leftovers(&t.models).is_empty(), "{:?}", leftovers(&t.models));
}

#[test]
fn a_file_swapped_in_for_the_link_is_caught_by_its_inode_and_removed() {
    let t = setup();
    let before = t.store.snapshot();
    let blobs = std::fs::canonicalize(t.store.blobs()).unwrap();
    let stop = AtomicBool::new(false);
    let target = t.models.join("from-ollama/m/m.gguf");
    for link in [swapped as fn(&Path, &Path) -> std::io::Result<()>, symlinked] {
        let r = files::link_one(&blobs, &t.blob, &target, &t.models, &io(&stop, link));
        assert!(matches!(&r, Err(Fail::Bad(m)) if m.contains("not the blob that was checked")), "{r:?}");
        assert!(std::fs::symlink_metadata(files::temp_of(&target)).is_err() && std::fs::symlink_metadata(&target).is_err());
    }
    assert_eq!(t.store.snapshot(), before);
}

#[test]
fn the_target_folder_must_be_inside_the_models_folder_and_reached_through_no_link() {
    let t = setup();
    let blobs = std::fs::canonicalize(t.store.blobs()).unwrap();
    let stop = AtomicBool::new(false);
    let outside = t._d.path().join("elsewhere/m.gguf");
    assert!(matches!(files::link_one(&blobs, &t.blob, &outside, &t.models, &io(&stop, files::hard_link)), Err(Fail::Bad(m)) if m.contains("not a folder inside the models folder")));
    let up = t.models.join("from-ollama/../../m.gguf");
    assert!(files::link_one(&blobs, &t.blob, &up, &t.models, &io(&stop, files::hard_link)).is_err());
    // A folder of the models folder that is a link to somewhere else.
    std::fs::create_dir_all(t._d.path().join("away")).unwrap();
    std::fs::create_dir_all(t.models.join("from-ollama")).unwrap();
    std::os::unix::fs::symlink(t._d.path().join("away"), t.models.join("from-ollama/m")).unwrap();
    assert!(files::link_one(&blobs, &t.blob, &t.models.join("from-ollama/m/m.gguf"), &t.models, &io(&stop, files::hard_link)).is_err());
    assert!(walkdir(&t._d.path().join("away")).is_empty(), "nothing was written through the link");
    assert!(!outside.exists());
}

#[test]
fn a_leftover_temp_is_never_overwritten_and_cancel_stops_the_hash() {
    let t = setup();
    let blobs = std::fs::canonicalize(t.store.blobs()).unwrap();
    let target = t.models.join("from-ollama/m/m.gguf");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(files::temp_of(&target), b"someone's").unwrap();
    let stop = AtomicBool::new(false);
    assert!(matches!(files::link_one(&blobs, &t.blob, &target, &t.models, &io(&stop, files::hard_link)), Err(Fail::Bad(m)) if m.contains("leftover")));
    assert_eq!(std::fs::read(files::temp_of(&target)).unwrap(), b"someone's");
    std::fs::remove_file(files::temp_of(&target)).unwrap();
    // A blob of more than one chunk, cancelled: stopped at the first chunk's end, nothing left.
    let big = {
        let mut b = gguf("qwen2", "big", true, None);
        b.resize((files::CHUNK + 10) as usize, 0);
        b
    };
    let hex = t.store.blob(&big);
    let blob = Blob { hex, size: big.len() as u64 };
    let stop = AtomicBool::new(true);
    let seen = std::sync::Mutex::new(Vec::new());
    let progress = |n: u64| seen.lock().unwrap().push(n);
    let io = Io { cancel: &stop, progress: &progress, link: files::hard_link };
    assert_eq!(files::copy_one(&blobs, &blob, &target, &t.models, &io), Err(Fail::Cancelled));
    assert_eq!(*seen.lock().unwrap(), vec![files::CHUNK], "it stopped after the first chunk");
    assert!(leftovers(&t.models).is_empty());
    assert_eq!(files::room_for(1000), 1100);
    assert_eq!(Fail::Cancelled.text(), "cancelled");
}

#[test]
fn a_blob_whose_size_differs_from_the_manifest_is_refused() {
    let t = setup();
    let blobs = std::fs::canonicalize(t.store.blobs()).unwrap();
    let stop = AtomicBool::new(false);
    let wrong = Blob { hex: t.blob.hex.clone(), size: t.blob.size + 1 };
    let r = files::link_one(&blobs, &wrong, &t.models.join("from-ollama/m/m.gguf"), &t.models, &io(&stop, files::hard_link));
    assert!(matches!(&r, Err(Fail::Bad(m)) if m.contains("the manifest says")), "{r:?}");
}

#[test]
fn the_migration_never_creates_the_models_folder() {
    let t = setup();
    let blobs = std::fs::canonicalize(t.store.blobs()).unwrap();
    let stop = AtomicBool::new(false);
    // The disk of the models folder is not mounted: nothing is made at its place, by a link or by a copy.
    std::fs::remove_dir_all(&t.models).unwrap();
    let target = t.models.join("from-ollama/m/m.gguf");
    for r in [files::link_one(&blobs, &t.blob, &target, &t.models, &io(&stop, files::hard_link)), files::copy_one(&blobs, &t.blob, &target, &t.models, &io(&stop, exdev))] {
        assert!(matches!(&r, Err(Fail::Bad(m)) if m.contains("is not there: nothing is moved into it")), "{r:?}");
    }
    assert!(!t.models.exists());
}
