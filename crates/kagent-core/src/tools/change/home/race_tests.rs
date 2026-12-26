//! The races between the judgment of a write and the write itself (agents.md section 2b, tools.md section 4; security work). Each
//! race is made deterministic: the judgment is taken, the test changes the file system, then the write runs; or the test-only seam
//! `judged::hook::before_cut` changes it between the open and the cut. A fake home under the target's scratch folder.

use std::os::unix::fs::symlink;
use std::path::Path;

use super::super::judged::{hook, id_of_meta, Judged, CHANGED};
use super::target;
use super::tests::scratch;
use crate::tool::ResultKind;
use crate::tools::change::{edit_home, write_home};

/// What the second look of a subagent's call would judge: the resolved path and the file there.
fn judge(home: &Path, typed: &str) -> Judged {
    let path = target(home, typed).unwrap();
    let id = std::fs::metadata(&path).ok().map(|m| id_of_meta(&m));
    Judged { path, id, text: None }
}

fn not_done(out: &crate::tool::ToolOutput) {
    assert_eq!((out.kind, out.content.as_str()), (ResultKind::NotDone, CHANGED), "{}", out.content);
}

#[tokio::test]
async fn a_link_put_at_the_name_after_the_judgment_is_not_written_and_the_other_file_is_unchanged() {
    let s = scratch();
    std::fs::write(s.home.join("a.txt"), "judged").unwrap();
    std::fs::write(s.home.join("other.txt"), "the owner's other file").unwrap();
    let judged = judge(&s.home, &s.typed("a.txt"));
    std::fs::rename(s.home.join("a.txt"), s.home.join("a.old")).unwrap();
    symlink(s.home.join("other.txt"), s.home.join("a.txt")).unwrap();
    for mode in ["overwrite", "append"] {
        not_done(&write_home(&s.ctx("race-link"), &s.home, &s.typed("a.txt"), "agent text", mode, Some(judged.clone())).await.unwrap());
    }
    not_done(&edit_home(&s.ctx("race-link"), &s.home, &s.typed("a.txt"), "the owner's", "agent", Some(judged)).await.unwrap());
    assert_eq!(std::fs::read_to_string(s.home.join("other.txt")).unwrap(), "the owner's other file");
    assert_eq!(std::fs::read_to_string(s.home.join("a.old")).unwrap(), "judged");
    assert!(s.journal_paths().is_empty(), "nothing recorded");
}

/// The path rule: a folder swapped for a link resolves elsewhere, where no file is either; only the path tells them apart.
#[tokio::test]
async fn a_folder_swapped_for_a_link_after_the_judgment_is_not_written() {
    let s = scratch();
    std::fs::create_dir_all(s.home.join("work")).unwrap();
    std::fs::create_dir_all(s.home.join("elsewhere")).unwrap();
    let judged = judge(&s.home, &s.typed("work/new.txt"));
    assert_eq!(judged.id, None, "no file was there");
    std::fs::rename(s.home.join("work"), s.home.join("work.old")).unwrap();
    symlink(s.home.join("elsewhere"), s.home.join("work")).unwrap();
    not_done(&write_home(&s.ctx("race-folder"), &s.home, &s.typed("work/new.txt"), "x", "overwrite", Some(judged)).await.unwrap());
    assert!(!s.home.join("elsewhere/new.txt").exists() && !s.home.join("work.old/new.txt").exists(), "nothing created");
}

/// The file rule: a regular file moved onto the judged name is another device and inode.
#[tokio::test]
async fn a_regular_file_moved_onto_the_name_after_the_judgment_is_not_written() {
    let s = scratch();
    std::fs::write(s.home.join("a.txt"), "judged").unwrap();
    std::fs::write(s.home.join("binary.bin"), [0x89, b'P', 0xff]).unwrap();
    let judged = judge(&s.home, &s.typed("a.txt"));
    std::fs::rename(s.home.join("binary.bin"), s.home.join("a.txt")).unwrap();
    not_done(&write_home(&s.ctx("race-moved"), &s.home, &s.typed("a.txt"), "x", "overwrite", Some(judged)).await.unwrap());
    assert_eq!(std::fs::read(s.home.join("a.txt")).unwrap(), [0x89, b'P', 0xff]);
}

/// The create-new rule: judged absent, a file put at the name between the open and the cut is not written over.
#[tokio::test]
async fn a_file_put_at_a_name_judged_absent_is_not_written_over() {
    let s = scratch();
    let judged = judge(&s.home, &s.typed("new.txt"));
    assert_eq!(judged.id, None);
    let at = s.home.join("new.txt");
    let put = at.clone();
    hook::before_cut(&judged.path, move || std::fs::write(&put, "came meanwhile").unwrap());
    not_done(&write_home(&s.ctx("race-new"), &s.home, &s.typed("new.txt"), "x", "overwrite", Some(judged)).await.unwrap());
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "came meanwhile");
}

/// The look right before the cut, for the main agent too (no judgment): a file moved onto the name after the open stops the write.
#[tokio::test]
async fn a_file_moved_onto_the_name_after_the_open_stops_the_write_without_a_judgment() {
    let s = scratch();
    std::fs::write(s.home.join("a.txt"), "mine").unwrap();
    std::fs::write(s.home.join("b.txt"), "the owner's b").unwrap();
    let (a, b, old) = (s.home.join("a.txt"), s.home.join("b.txt"), s.home.join("a.old"));
    let (a2, b2, old2) = (a.clone(), b.clone(), old.clone());
    hook::before_cut(&a, move || {
        std::fs::rename(&a2, &old2).unwrap();
        std::fs::rename(&b2, &a2).unwrap();
    });
    not_done(&write_home(&s.ctx("race-cut"), &s.home, &s.typed("a.txt"), "x", "overwrite", None).await.unwrap());
    assert_eq!((std::fs::read_to_string(&a).unwrap().as_str(), std::fs::read_to_string(&old).unwrap().as_str()), ("the owner's b", "mine"));
    assert!(s.journal_paths().is_empty());
}

/// `edit_file` resolves once and reads and writes one open file: a swap between its two former resolutions changes neither file.
#[tokio::test]
async fn an_edit_with_a_swap_between_the_read_and_the_write_changes_neither_file() {
    let s = scratch();
    std::fs::write(s.home.join("a.txt"), "alpha beta").unwrap();
    std::fs::write(s.home.join("b.txt"), "alpha gamma").unwrap();
    let (a, b, old) = (s.home.join("a.txt"), s.home.join("b.txt"), s.home.join("a.old"));
    let (a2, b2, old2) = (a.clone(), b.clone(), old.clone());
    hook::before_cut(&a, move || {
        std::fs::rename(&a2, &old2).unwrap();
        std::fs::rename(&b2, &a2).unwrap();
    });
    not_done(&edit_home(&s.ctx("race-edit"), &s.home, &s.typed("a.txt"), "alpha", "omega", None).await.unwrap());
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "alpha gamma", "the file moved in is unchanged");
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "alpha beta", "the file read is unchanged");
    assert!(s.journal_paths().is_empty());
}

/// With a judgment that matches, the write goes on as before.
#[tokio::test]
async fn a_judged_write_of_the_judged_file_is_written() {
    let s = scratch();
    std::fs::write(s.home.join("a.txt"), "old").unwrap();
    let judged = judge(&s.home, &s.typed("a.txt"));
    let out = write_home(&s.ctx("race-ok"), &s.home, &s.typed("a.txt"), "new", "overwrite", Some(judged)).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(std::fs::read_to_string(s.home.join("a.txt")).unwrap(), "new");
    let judged = judge(&s.home, &s.typed("fresh.txt"));
    let out = write_home(&s.ctx("race-ok"), &s.home, &s.typed("fresh.txt"), "made", "create", Some(judged)).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(std::fs::read_to_string(s.home.join("fresh.txt")).unwrap(), "made");
}

/// A file moved onto the name during the write (after the content went to the judged file, before the last look): the call does
/// not report success, nothing is journaled, and the scope names no file written, so the overwrite rule records nothing.
#[tokio::test]
async fn a_file_moved_onto_the_name_during_the_write_is_not_success_and_not_recorded() {
    use super::super::judged::{Scope, JUDGED};
    let s = scratch();
    std::fs::write(s.home.join("a.txt"), "judged").unwrap();
    std::fs::write(s.home.join("b.txt"), "the owner's b").unwrap();
    let judged = judge(&s.home, &s.typed("a.txt"));
    let (a, b, old) = (s.home.join("a.txt"), s.home.join("b.txt"), s.home.join("a.old"));
    let (a2, b2, old2) = (a.clone(), b.clone(), old.clone());
    hook::after_write(&a, move || {
        std::fs::rename(&a2, &old2).unwrap();
        std::fs::rename(&b2, &a2).unwrap();
    });
    let scope = Scope::new(Some(judged.clone()));
    let out = JUDGED.scope(scope.clone(), write_home(&s.ctx("race-during"), &s.home, &s.typed("a.txt"), "agent text", "overwrite", Some(judged))).await.unwrap();
    assert_eq!(out.kind, ResultKind::UnknownOutcome, "{}", out.content);
    assert!(out.content.contains("another file was put at") && out.content.contains("not in the change journal"), "{}", out.content);
    assert_eq!(scope.written(), None, "nothing to record as the child's own");
    assert_eq!((std::fs::read_to_string(&a).unwrap().as_str(), std::fs::read_to_string(&old).unwrap().as_str()), ("the owner's b", "agent text"));
    assert!(s.journal_paths().is_empty());
}

/// The scope gets the file the write wrote, from its descriptor: a new file and a rewritten one.
#[tokio::test]
async fn the_scope_names_the_file_the_write_wrote() {
    use super::super::judged::{Scope, JUDGED};
    let s = scratch();
    let scope = Scope::new(None);
    let out = JUDGED.scope(scope.clone(), write_home(&s.ctx("race-slot"), &s.home, &s.typed("new.txt"), "made", "create", None)).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    let m = std::fs::metadata(s.home.join("new.txt")).unwrap();
    assert_eq!(scope.written(), Some(id_of_meta(&m)));
}

/// The owner's path: a judged file removed before the open is refused as changed and not created (the same rule as the worker's).
#[tokio::test]
async fn a_judged_file_that_is_gone_is_not_created_empty() {
    let s = scratch();
    std::fs::write(s.home.join("a.txt"), "judged").unwrap();
    let judged = judge(&s.home, &s.typed("a.txt"));
    std::fs::remove_file(s.home.join("a.txt")).unwrap();
    not_done(&write_home(&s.ctx("race-gone"), &s.home, &s.typed("a.txt"), "x", "overwrite", Some(judged)).await.unwrap());
    assert!(!s.home.join("a.txt").exists() && s.journal_paths().is_empty());
}

/// What was judged about the content is checked at the write (S4 of the security review): judged text, rewritten in place to binary
/// meanwhile (the same inode), is refused as changed; nothing is overwritten and nothing is journaled.
#[tokio::test]
async fn a_file_judged_text_and_rewritten_in_place_to_binary_is_not_written() {
    let s = scratch();
    let a = s.home.join("a.txt");
    std::fs::write(&a, "judged text").unwrap();
    let mut judged = judge(&s.home, &s.typed("a.txt"));
    judged.text = Some(true);
    std::fs::OpenOptions::new().write(true).truncate(true).open(&a).and_then(|mut f| std::io::Write::write_all(&mut f, &[0x89, b'P', 0xff])).unwrap();
    assert_eq!(judge(&s.home, &s.typed("a.txt")).id, judged.id, "the same file");
    not_done(&write_home(&s.ctx("race-content"), &s.home, &s.typed("a.txt"), "x", "overwrite", Some(judged)).await.unwrap());
    assert_eq!(std::fs::read(&a).unwrap(), [0x89, b'P', 0xff]);
    assert!(s.journal_paths().is_empty(), "no undo that would remove the file");
}

/// The owner's overwrite of a file that is not text keeps no copy: no undo is recorded (it would remove the file) and the result
/// says the change cannot be undone.
#[tokio::test]
async fn the_owners_overwrite_of_a_binary_file_has_no_undo_and_says_so() {
    let s = scratch();
    std::fs::write(s.home.join("logo.png"), [0x89, b'P', 0xff]).unwrap();
    let out = write_home(&s.ctx("binary"), &s.home, &s.typed("logo.png"), "x", "overwrite", None).await.unwrap();
    assert!(!out.is_error && out.content.ends_with("No copy of the old content was kept (it is not UTF-8 text), so this change cannot be undone."), "{}", out.content);
    assert_eq!(s.journal_paths(), vec![(s.typed("logo.png"), String::new())], "journaled, without an undo");
}

/// Another birth time at the same device and inode, as when a freed inode number is reused by a new file (S5 of the security
/// review): not the judged file. Where the file system gives no birth time, any judged birth time differs from none too.
pub(super) fn reborn(mut j: Judged) -> Judged {
    if let Some((dev, ino, born)) = j.id {
        let other = born.map_or(std::time::SystemTime::UNIX_EPOCH, |t| t + std::time::Duration::from_secs(1));
        j.id = Some((dev, ino, Some(other)));
    }
    j
}

#[tokio::test]
async fn a_reused_inode_with_another_birth_time_is_not_the_judged_file() {
    let s = scratch();
    std::fs::write(s.home.join("a.txt"), "the owner's").unwrap();
    let judged = reborn(judge(&s.home, &s.typed("a.txt")));
    not_done(&write_home(&s.ctx("race-reborn"), &s.home, &s.typed("a.txt"), "x", "overwrite", Some(judged)).await.unwrap());
    assert_eq!(std::fs::read_to_string(s.home.join("a.txt")).unwrap(), "the owner's");
}

/// A call that was cancelled or timed out before its write began writes nothing (S6 of the security review: the blocking write
/// outlives the call's future).
#[tokio::test]
async fn a_cancelled_call_does_not_begin_its_write() {
    let s = scratch();
    std::fs::write(s.home.join("a.txt"), "the owner's").unwrap();
    let ctx = s.ctx("cancelled");
    ctx.cancel.cancel();
    let out = write_home(&ctx, &s.home, &s.typed("a.txt"), "x", "overwrite", None).await.unwrap();
    assert!(out.is_error && out.content.contains("cancelled or timed out before the write began"), "{}", out.content);
    assert_eq!(std::fs::read_to_string(s.home.join("a.txt")).unwrap(), "the owner's");
    assert!(s.journal_paths().is_empty());
}
