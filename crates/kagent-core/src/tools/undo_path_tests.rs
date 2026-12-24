//! A file undo at a recorded path (tools.md section 8, `undo_change`; security work): a link put at the recorded path after the
//! change was journaled is not written through, a created file is removed only as a file, each record stays in its folder, and
//! a refusal leaves the change `Applied`. A fake home and an "outside" folder side by side under the target folder's scratch
//! space: never the real home.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use crate::journal::{Change, ChangeJournal, ChangeStatus};
use crate::tool::{ToolContext, ToolOutput, ToolServices};
use crate::tools::privop::PrivClient;
use crate::tools::undo::run_undo_in;

struct Scratch {
    _dir: tempfile::TempDir,
    home: PathBuf,
    outside: PathBuf,
    journal: Arc<ChangeJournal>,
    ctx: ToolContext,
}

fn scratch() -> Scratch {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/undo-link-tests");
    std::fs::create_dir_all(&base).unwrap();
    let dir = tempfile::tempdir_in(&base).unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (home, outside) = (root.join("home"), root.join("outside"));
    std::fs::create_dir_all(home.join("docs")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let journal = Arc::new(ChangeJournal::new(root.join("journal")).unwrap());
    let mut ctx = ToolContext::standalone(Duration::from_secs(30), 64 * 1024);
    ctx.services = Some(Arc::new(ToolServices::new(journal.clone(), Arc::new(PrivClient::with_path("/nonexistent/kagent-priv")))));
    Scratch { _dir: dir, home, outside, journal, ctx }
}

impl Scratch {
    /// A journaled change with this undo, `Applied`.
    fn record(&self, undo: Value) -> String {
        let id = ChangeJournal::new_id();
        let change = Change {
            id: id.clone(),
            ts: chrono::Utc::now(),
            session_id: String::new(),
            call_id: "c".into(),
            tool: "write_file".into(),
            summary: "a change".into(),
            op: json!({"kind": "user"}),
            undo: Some(undo),
            privileged: false,
            status: ChangeStatus::Applied,
            before: None,
            after: None,
            undone_at: None,
            note: None,
        };
        self.journal.save(&change).unwrap();
        id
    }
    /// A backup in the journal folder, as `backup_file` writes it.
    fn backup(&self, text: &str) -> PathBuf {
        let p = self.journal.dir().join(format!("bak_{}", uuid::Uuid::new_v4().simple()));
        std::fs::write(&p, text).unwrap();
        p
    }
    async fn undo(&self, id: &str) -> ToolOutput {
        run_undo_in(&self.ctx, id, &self.home, &self.outside.join("no-crash-dir")).await.unwrap()
    }
    fn status(&self, id: &str) -> ChangeStatus {
        self.journal.get(id).unwrap().status
    }
    /// Refused in plain words, nothing saved: still undoable.
    fn assert_refused(&self, out: &ToolOutput, id: &str, words: &str) {
        assert!(out.is_error && out.content.contains("refused") && out.content.contains(words), "{}", out.content);
        let c = self.journal.get(id).unwrap();
        assert_eq!((c.status, c.undone_at), (ChangeStatus::Applied, None), "a refused undo changed nothing: {}", out.content);
    }
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

#[tokio::test]
async fn a_normal_undo_puts_the_old_content_back() {
    let s = scratch();
    let f = s.home.join("docs/a.txt");
    std::fs::write(&f, "new").unwrap();
    let id = s.record(json!({"kind": "user", "action": "restore_file", "path": f, "backup": s.backup("old")}));
    let out = s.undo(&id).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!((read(&f), s.status(&id)), ("old".to_string(), ChangeStatus::Undone));
}

#[tokio::test]
async fn a_file_swapped_for_a_link_to_outside_is_not_written_through() {
    let s = scratch();
    let (f, secret) = (s.home.join("docs/a.txt"), s.outside.join("secret"));
    std::fs::write(&secret, "outside").unwrap();
    let id = s.record(json!({"kind": "user", "action": "restore_file", "path": f, "backup": s.backup("old")}));
    symlink(&secret, &f).unwrap();
    let out = s.undo(&id).await;
    s.assert_refused(&out, &id, "outside your home directory");
    assert_eq!(read(&secret), "outside");
}

#[tokio::test]
async fn a_dangling_link_at_the_recorded_path_is_not_written_through() {
    let s = scratch();
    let (f, nowhere) = (s.home.join("docs/a.txt"), s.outside.join("made-by-the-undo"));
    let id = s.record(json!({"kind": "user", "action": "restore_file", "path": f, "backup": s.backup("old")}));
    symlink(&nowhere, &f).unwrap();
    let out = s.undo(&id).await;
    s.assert_refused(&out, &id, "does not exist");
    assert!(!nowhere.exists() && std::fs::symlink_metadata(&f).unwrap().file_type().is_symlink());
}

#[tokio::test]
async fn a_middle_folder_swapped_for_a_link_to_outside_is_not_written_through() {
    let s = scratch();
    let f = s.home.join("docs/a.txt");
    std::fs::write(s.outside.join("a.txt"), "outside").unwrap();
    let id = s.record(json!({"kind": "user", "action": "restore_file", "path": f, "backup": s.backup("old")}));
    std::fs::remove_dir_all(s.home.join("docs")).unwrap();
    symlink(&s.outside, s.home.join("docs")).unwrap();
    let out = s.undo(&id).await;
    s.assert_refused(&out, &id, "no longer inside your home directory");
    assert_eq!(read(&s.outside.join("a.txt")), "outside");
}

#[tokio::test]
async fn an_old_record_with_the_path_as_typed_still_undoes() {
    let s = scratch();
    // Before the rule: no `root`, the path as typed (`~/`), or through a link inside the home folder that was there then.
    let f = s.home.join("docs/a.txt");
    std::fs::write(&f, "new").unwrap();
    let id = s.record(json!({"kind": "user", "action": "restore_file", "path": "~/docs/a.txt", "backup": s.backup("old")}));
    let out = s.undo(&id).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(read(&f), "old");
    symlink(s.home.join("docs"), s.home.join("alias")).unwrap();
    symlink(&f, s.home.join("dotfile")).unwrap();
    for typed in [s.home.join("alias/a.txt"), s.home.join("dotfile")] {
        std::fs::write(&f, "new").unwrap();
        let id = s.record(json!({"kind": "user", "action": "restore_file", "path": typed, "backup": s.backup("old")}));
        let out = s.undo(&id).await;
        assert!(!out.is_error, "{}: {}", typed.display(), out.content);
        assert_eq!((read(&f), s.status(&id)), ("old".to_string(), ChangeStatus::Undone));
    }
    assert!(std::fs::symlink_metadata(s.home.join("dotfile")).unwrap().file_type().is_symlink(), "the link inside the home stays a link");
}

#[tokio::test]
async fn the_undo_of_a_created_file_never_removes_through_a_link() {
    let s = scratch();
    let (f, keep) = (s.home.join("docs/new.txt"), s.outside.join("keep"));
    std::fs::write(&keep, "outside").unwrap();
    // A link at the path, even one to a file inside the home folder: neither the link nor its target is removed.
    let inner = s.home.join("docs/inner.txt");
    std::fs::write(&inner, "mine").unwrap();
    for target in [&keep, &inner] {
        let id = s.record(json!({"kind": "user", "action": "restore_file", "path": f, "backup": null}));
        symlink(target, &f).unwrap();
        let out = s.undo(&id).await;
        s.assert_refused(&out, &id, "is a link now");
        assert!(target.exists() && std::fs::symlink_metadata(&f).is_ok());
        std::fs::remove_file(&f).unwrap();
    }
    // A middle folder swapped for a link to outside: the file of the same name there stays.
    std::fs::write(s.outside.join("new.txt"), "outside").unwrap();
    let id = s.record(json!({"kind": "user", "action": "restore_file", "path": f, "backup": null}));
    std::fs::remove_dir_all(s.home.join("docs")).unwrap();
    symlink(&s.outside, s.home.join("docs")).unwrap();
    let out = s.undo(&id).await;
    s.assert_refused(&out, &id, "no longer inside your home directory");
    assert!(s.outside.join("new.txt").exists());
    // The normal case: the file it created is removed.
    std::fs::remove_file(s.home.join("docs")).unwrap();
    std::fs::create_dir(s.home.join("docs")).unwrap();
    std::fs::write(&f, "created").unwrap();
    let out = s.undo(&id).await;
    assert!(!out.is_error && !f.exists(), "{}", out.content);
}

#[tokio::test]
async fn a_record_with_a_root_stays_in_it_and_never_follows_a_link() {
    let s = scratch();
    // A worker's task folder outside the home folder: its own root.
    let task = s.outside.join("task");
    std::fs::create_dir_all(task.join("src")).unwrap();
    let f = task.join("src/a.rs");
    std::fs::write(&f, "new").unwrap();
    let rec = |s: &Scratch| s.record(json!({"kind": "user", "action": "restore_file", "path": f, "backup": s.backup("old"), "root": task}));
    let id = rec(&s);
    assert!(!s.undo(&id).await.is_error);
    assert_eq!(read(&f), "old");
    // A link at the file, even to a file in the same folder, is not followed.
    let other = task.join("src/b.rs");
    std::fs::write(&other, "b").unwrap();
    let id = rec(&s);
    std::fs::remove_file(&f).unwrap();
    symlink(&other, &f).unwrap();
    s.assert_refused(&s.undo(&id).await, &id, "is a link now");
    assert_eq!(read(&other), "b");
    std::fs::remove_file(&f).unwrap();
    // A middle folder swapped for a link out of the task folder.
    let elsewhere = s.outside.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("a.rs"), "elsewhere").unwrap();
    let id = rec(&s);
    std::fs::remove_dir_all(task.join("src")).unwrap();
    symlink(&elsewhere, task.join("src")).unwrap();
    s.assert_refused(&s.undo(&id).await, &id, "now leads outside");
    assert_eq!(read(&elsewhere.join("a.rs")), "elsewhere");
    // The root itself swapped for a link.
    let id = rec(&s);
    std::fs::rename(&task, s.outside.join("task-moved")).unwrap();
    symlink(&elsewhere, &task).unwrap();
    s.assert_refused(&s.undo(&id).await, &id, "now leads elsewhere");
    assert_eq!(read(&elsewhere.join("a.rs")), "elsewhere");
}

#[tokio::test]
async fn a_backup_that_became_a_link_is_not_read() {
    let s = scratch();
    let (f, secret) = (s.home.join("docs/a.txt"), s.outside.join("secret"));
    std::fs::write(&f, "new").unwrap();
    std::fs::write(&secret, "a secret").unwrap();
    let bak = s.backup("old");
    let id = s.record(json!({"kind": "user", "action": "restore_file", "path": f, "backup": bak}));
    std::fs::remove_file(&bak).unwrap();
    symlink(&secret, &bak).unwrap();
    let out = s.undo(&id).await;
    assert!(out.is_error, "{}", out.content);
    assert_eq!(read(&f), "new", "the secret was not copied into the file");
}

#[tokio::test]
async fn a_folder_is_moved_back_only_inside_its_folder() {
    let s = scratch();
    let trash = s.home.join(".local/share/Trash/files");
    std::fs::create_dir_all(trash.join("pip")).unwrap();
    std::fs::create_dir_all(s.home.join(".cache")).unwrap();
    let to = s.home.join(".cache/pip");
    // `.cache` swapped for a link to outside: not moved there (old record without a root, and a new one with it).
    std::fs::rename(s.home.join(".cache"), s.home.join(".cache-real")).unwrap();
    symlink(&s.outside, s.home.join(".cache")).unwrap();
    for root in [Value::Null, json!(s.home.join(".cache-real"))] {
        let id = s.record(json!({"kind": "user", "action": "restore_moved", "from": trash.join("pip"), "to": to, "root": root}));
        s.assert_refused(&s.undo(&id).await, &id, "outside");
        assert!(!s.outside.join("pip").exists() && trash.join("pip").exists());
    }
    std::fs::remove_file(s.home.join(".cache")).unwrap();
    std::fs::rename(s.home.join(".cache-real"), s.home.join(".cache")).unwrap();
    // A link put at the old place is not replaced.
    symlink(&s.outside, &to).unwrap();
    let id = s.record(json!({"kind": "user", "action": "restore_moved", "from": trash.join("pip"), "to": to}));
    s.assert_refused(&s.undo(&id).await, &id, "not overwritten");
    std::fs::remove_file(&to).unwrap();
    // The trashed copy swapped for a link: nothing is moved.
    std::fs::rename(trash.join("pip"), trash.join("pip-real")).unwrap();
    symlink(&s.outside, trash.join("pip")).unwrap();
    s.assert_refused(&s.undo(&id).await, &id, "is a link now");
    std::fs::remove_file(trash.join("pip")).unwrap();
    std::fs::rename(trash.join("pip-real"), trash.join("pip")).unwrap();
    // The normal case.
    let out = s.undo(&id).await;
    assert!(!out.is_error && to.is_dir() && !trash.join("pip").exists(), "{}", out.content);
}

/// The owner's write and edit name their root, the resolved home folder (tools.md section 8): the undo refuses a link put at the
/// recorded path, also one to another file inside the home folder, and a folder on the way that now leads outside; a refusal
/// leaves the change undoable, and once the path is put right it undoes.
#[tokio::test]
async fn the_owners_write_and_edit_name_their_root_and_their_undo_stays_inside_it() {
    use crate::tools::change::{edit_home, write_home};
    let s = scratch();
    let (f, other) = (s.home.join("docs/a.txt"), s.home.join("docs/other.txt"));
    std::fs::write(&f, "old").unwrap();
    std::fs::write(&other, "the owner's other").unwrap();
    let out = write_home(&s.ctx, &s.home, &f.display().to_string(), "new", "overwrite", None).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    let out = edit_home(&s.ctx, &s.home, &f.display().to_string(), "new", "edited", None).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    let changes = s.journal.list(10);
    assert_eq!(changes.len(), 2);
    let edit_id = changes.iter().find(|c| c.tool == "edit_file").unwrap().id.clone();
    let write_id = changes.iter().find(|c| c.tool == "write_file").unwrap().id.clone();
    // A link to another file of the home folder at the recorded path: without `root` it would be followed (it stays in $HOME).
    std::fs::rename(&f, s.home.join("docs/a.moved")).unwrap();
    symlink(&other, &f).unwrap();
    s.assert_refused(&s.undo(&write_id).await, &write_id, "is a link now");
    s.assert_refused(&s.undo(&edit_id).await, &edit_id, "is a link now");
    assert_eq!(read(&other), "the owner's other");
    // The folder on the way now leads outside the root.
    std::fs::remove_file(&f).unwrap();
    std::fs::rename(s.home.join("docs"), s.home.join("docs.real")).unwrap();
    std::fs::write(s.outside.join("a.txt"), "outside").unwrap();
    symlink(&s.outside, s.home.join("docs")).unwrap();
    s.assert_refused(&s.undo(&write_id).await, &write_id, "now leads outside");
    assert_eq!(read(&s.outside.join("a.txt")), "outside");
    // Put right, it undoes.
    std::fs::remove_file(s.home.join("docs")).unwrap();
    std::fs::rename(s.home.join("docs.real"), s.home.join("docs")).unwrap();
    std::fs::rename(s.home.join("docs/a.moved"), &f).unwrap();
    let out = s.undo(&write_id).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!((read(&f), s.status(&write_id)), ("old".to_string(), ChangeStatus::Undone));
}

/// An owner's record written before `root` (none in it) still undoes as before: a link at the recorded path to another file inside
/// the home folder is followed, as the write itself followed it then.
#[tokio::test]
async fn an_old_owner_record_without_root_follows_a_link_inside_home_as_before() {
    let s = scratch();
    let (f, real) = (s.home.join("docs/a.txt"), s.home.join("docs/real.txt"));
    std::fs::write(&real, "new").unwrap();
    symlink(&real, &f).unwrap();
    let id = s.record(json!({"kind": "user", "action": "restore_file", "path": f, "backup": s.backup("old")}));
    let out = s.undo(&id).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!((read(&real), s.status(&id)), ("old".to_string(), ChangeStatus::Undone));
    assert!(std::fs::symlink_metadata(&f).unwrap().file_type().is_symlink(), "the link stays");
}
