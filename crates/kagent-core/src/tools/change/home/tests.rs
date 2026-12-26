//! The home rule with a link as the last part of the path (tools.md section 4, `write_file`; security work). A fake home and an
//! "outside" folder side by side under the target folder's scratch space: never the real home.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::{existing_inside, read, target, write, Refused};
use crate::tool::{ToolContext, ToolServices};
use crate::tools::change::{edit_home, write_home};

/// A fake home `home/` and a folder `outside/` beside it, both resolved, and the journal folder.
pub(super) struct Scratch {
    _dir: tempfile::TempDir,
    pub(super) home: PathBuf,
    pub(super) outside: PathBuf,
    journal: Arc<crate::journal::ChangeJournal>,
}

pub(super) fn scratch() -> Scratch {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/home-path-link-tests");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(&base).unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (home, outside) = (root.join("home"), root.join("outside"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let journal = Arc::new(crate::journal::ChangeJournal::new(root.join("journal")).unwrap());
    Scratch { _dir: dir, home, outside, journal }
}

impl Scratch {
    pub(super) fn ctx(&self, session: &str) -> ToolContext {
        let services = Arc::new(ToolServices::new(self.journal.clone(), Arc::new(crate::tools::privop::PrivClient::direct("/unused"))));
        let mut ctx = crate::tools::root_tests::ctx(services);
        ctx.session_id = format!("home-path-link-{session}");
        ctx
    }
    pub(super) fn typed(&self, name: &str) -> String {
        self.home.join(name).display().to_string()
    }
    /// Every path the journal recorded: the record's and the undo's.
    pub(super) fn journal_paths(&self) -> Vec<(String, String)> {
        let s = |v: &Value| v["path"].as_str().unwrap_or_default().to_string();
        self.journal.list(50).iter().map(|c| (s(&c.op), c.undo.as_ref().map(s).unwrap_or_default())).collect()
    }
}

#[tokio::test]
async fn a_last_part_link_to_a_file_outside_home_is_refused_and_that_file_is_unchanged() {
    let s = scratch();
    let secret = s.outside.join("secret.txt");
    std::fs::write(&secret, "outside text").unwrap();
    symlink(&secret, s.home.join("note.txt")).unwrap();
    let typed = s.typed("note.txt");
    let ctx = s.ctx("outside");
    for mode in ["overwrite", "append", "create"] {
        let out = write_home(&ctx, &s.home, &typed, "agent text", mode, None).await.unwrap();
        assert!(out.is_error, "{mode}: {}", out.content);
        assert_eq!(out.content, format!("{typed} is a link to a place outside your home directory, so nothing was written"), "{mode}");
    }
    let edit = edit_home(&ctx, &s.home, &typed, "outside", "agent", None).await.unwrap();
    assert!(edit.is_error && edit.content.contains("is a link to a place outside your home directory"), "{}", edit.content);
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "outside text", "the outside file is unchanged");
    assert!(s.journal_paths().is_empty(), "nothing recorded");
}

#[tokio::test]
async fn a_dangling_link_is_refused_and_nothing_is_created_at_its_target() {
    let s = scratch();
    let out_target = s.outside.join("new.txt");
    symlink(&out_target, s.home.join("dangling-out")).unwrap();
    // Dangling links are refused wherever they point, also inside the home (tools.md section 4).
    let in_target = s.home.join("new-inside.txt");
    symlink(&in_target, s.home.join("dangling-in")).unwrap();
    let ctx = s.ctx("dangling");
    for (name, made) in [("dangling-out", &out_target), ("dangling-in", &in_target)] {
        let typed = s.typed(name);
        for mode in ["overwrite", "create"] {
            let out = write_home(&ctx, &s.home, &typed, "x", mode, None).await.unwrap();
            assert!(out.is_error, "{name} {mode}: {}", out.content);
            assert_eq!(out.content, format!("{typed} is a link whose target does not exist (or its links loop): a file is never created through a link, so nothing was written"));
        }
        assert!(!made.exists(), "nothing created at {}", made.display());
    }
    // A loop is dangling too.
    symlink(s.home.join("loop-b"), s.home.join("loop-a")).unwrap();
    symlink(s.home.join("loop-a"), s.home.join("loop-b")).unwrap();
    assert!(matches!(target(&s.home, &s.typed("loop-a")), Err(Refused::Link(_))));
    assert!(s.journal_paths().is_empty());
}

#[tokio::test]
async fn a_link_to_a_file_inside_home_is_written_and_the_journal_names_the_resolved_file() {
    let s = scratch();
    let real = s.home.join("real.txt");
    std::fs::write(&real, "old").unwrap();
    let link = s.home.join("alias.txt");
    symlink(&real, &link).unwrap();
    let ctx = s.ctx("inside");
    let out = write_home(&ctx, &s.home, &link.display().to_string(), "new", "overwrite", None).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "new");
    assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "the link stays a link");
    let edit = edit_home(&ctx, &s.home, &link.display().to_string(), "new", "edited", None).await.unwrap();
    assert!(!edit.is_error, "{}", edit.content);
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "edited");
    let real_s = real.display().to_string();
    assert_eq!(s.journal_paths(), vec![(real_s.clone(), real_s.clone()), (real_s.clone(), real_s)], "record and undo name the resolved file");
}

#[tokio::test]
async fn a_chain_of_links_that_ends_outside_is_refused() {
    let s = scratch();
    let secret = s.outside.join("secret.txt");
    std::fs::write(&secret, "outside text").unwrap();
    symlink(&secret, s.home.join("b")).unwrap();
    symlink(s.home.join("b"), s.home.join("a")).unwrap();
    let out = write_home(&s.ctx("chain"), &s.home, &s.typed("a"), "x", "overwrite", None).await.unwrap();
    assert_eq!((out.is_error, out.content), (true, format!("{} is a link to a place outside your home directory, so nothing was written", s.typed("a"))));
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "outside text");
}

#[tokio::test]
async fn a_link_in_a_middle_part_behaves_as_before() {
    let s = scratch();
    std::fs::create_dir(s.home.join("realdir")).unwrap();
    symlink(s.home.join("realdir"), s.home.join("dirlink")).unwrap();
    symlink(&s.outside, s.home.join("outlink")).unwrap();
    let ctx = s.ctx("middle");
    let out = write_home(&ctx, &s.home, &s.typed("dirlink/f.txt"), "in", "overwrite", None).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(std::fs::read_to_string(s.home.join("realdir/f.txt")).unwrap(), "in");
    let resolved = s.home.join("realdir/f.txt").display().to_string();
    assert_eq!(s.journal_paths(), vec![(resolved.clone(), resolved)]);
    let out = write_home(&ctx, &s.home, &s.typed("outlink/f.txt"), "x", "overwrite", None).await.unwrap();
    assert!(out.is_error && out.content.starts_with(&format!("{} is not inside your home directory", s.typed("outlink/f.txt"))), "{}", out.content);
    assert!(!s.outside.join("f.txt").exists());
}

#[test]
fn tilde_dotdot_and_relative_forms_are_judged_as_before() {
    let s = scratch();
    assert_eq!(target(&s.home, "~/x.txt"), Ok(s.home.join("x.txt")));
    assert_eq!(target(&s.home, "~"), Err(Refused::Outside), "the home folder itself is never the target");
    assert_eq!(target(&s.home, &s.home.display().to_string()), Err(Refused::Outside));
    assert_eq!(target(&s.home, &format!("{}/../outside/x.txt", s.home.display())), Err(Refused::Outside));
    assert_eq!(target(&s.home, &format!("{}/sub/..", s.home.display())), Err(Refused::Outside), "a path ending in `..` names no file");
    assert_eq!(target(&s.home, "~/no-such-folder/x.txt"), Err(Refused::Outside), "its folder must exist");
    assert_eq!(target(&s.home, "x.txt"), Err(Refused::Outside), "a bare name has no folder to resolve");
    assert_eq!(target(&s.home, &s.outside.join("x.txt").display().to_string()), Err(Refused::Outside));
}

#[tokio::test]
async fn plain_files_are_written_as_before() {
    let s = scratch();
    let ctx = s.ctx("plain");
    let typed = s.typed("plain.txt");
    let out = write_home(&ctx, &s.home, &typed, "one", "create", None).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    let out = write_home(&ctx, &s.home, &typed, "two", "append", None).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(std::fs::read_to_string(s.home.join("plain.txt")).unwrap(), "onetwo");
    let again = write_home(&ctx, &s.home, &typed, "x", "create", None).await.unwrap();
    assert_eq!((again.is_error, again.content), (true, format!("{typed} already exists (mode create)")));
    let out = write_home(&ctx, &s.home, &typed, "three", "overwrite", None).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(std::fs::read_to_string(s.home.join("plain.txt")).unwrap(), "three");
    assert_eq!(s.journal_paths().len(), 3);
}

/// The race: the path is judged, then the file is swapped for a link before the write. The write and the read refuse it.
#[test]
fn a_link_swapped_in_after_the_check_is_not_followed() {
    let s = scratch();
    let secret = s.outside.join("secret.txt");
    std::fs::write(&secret, "outside text").unwrap();
    let file = s.home.join("swap.txt");
    std::fs::write(&file, "mine").unwrap();
    let real = target(&s.home, &file.display().to_string()).unwrap();
    std::fs::remove_file(&file).unwrap();
    symlink(&secret, &file).unwrap();
    let w = write(&real, "agent text", false).unwrap_err();
    assert!(w.contains("became a link after it was checked"), "{w}");
    let r = read(&real).unwrap_err();
    assert!(r.contains("became a link after it was checked"), "{r}");
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "outside text");
}

#[test]
fn a_folder_to_create_must_start_from_a_folder_inside_home() {
    let s = scratch();
    symlink(&s.outside, s.home.join("outlink")).unwrap();
    assert!(existing_inside(&s.home, &s.home.join("Documents/KAgent")));
    assert!(existing_inside(&s.home, &s.home));
    assert!(!existing_inside(&s.home, &s.home.join("outlink/new/dir")));
    symlink(s.outside.join("gone"), s.home.join("dangling")).unwrap();
    assert!(!existing_inside(&s.home, &s.home.join("dangling/new")));
}
