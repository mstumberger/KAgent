//! A link is not followed out of the folder a fix names (docs/specs/health.md section 6, rule 6; security work): the session and
//! autostart files, a known cache and the trash must resolve under the home folder, a backup and a `.trashinfo` are never written
//! through a link, and each record carries the folder its undo stays in. Temporary folders only.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use super::fix::*;
use super::fix_exec::*;
use super::samples::TRIAGE_SESSION;
use super::tests_fix::{run, world, World};
use crate::journal::ChangeStatus;
use crate::tools::undo::run_undo_in;

fn session_item(dir: &Path) -> Item {
    Item::RemoveSession { file: dir.join("ksmserver_1"), expected_parent: dir.to_path_buf(), groups: vec![("2".into(), "konsole".into())] }
}

fn autostart_item(dir: &Path) -> Item {
    Item::RemoveAutostart { file: dir.join("helper.desktop"), expected_parent: dir.to_path_buf(), command: "helper".into() }
}

const DESKTOP: &str = "[Desktop Entry]\nName=Helper\nExec=helper\n";

/// `~/.config` as a link to a folder outside the home folder, with a session file and an autostart file there.
fn config_outside(w: &World) -> PathBuf {
    let out = w.root.join("outside/config");
    for d in ["session", "autostart"] {
        std::fs::create_dir_all(out.join(d)).unwrap();
    }
    std::fs::write(out.join("session/ksmserver_1"), TRIAGE_SESSION).unwrap();
    std::fs::write(out.join("autostart/helper.desktop"), DESKTOP).unwrap();
    symlink(&out, w.env.home.join(".config")).unwrap();
    out
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    v.sort();
    v
}

#[tokio::test]
async fn a_session_file_in_a_folder_that_leads_outside_the_home_is_not_edited() {
    let w = world();
    let out = config_outside(&w);
    let o = run(&w, vec![session_item(&w.env.home.join(".config/session"))], &[]).await;
    assert!(matches!(&o[0], Outcome::Skipped { why, .. } if why.contains("outside your home folder")), "{o:?}");
    assert_eq!(std::fs::read_to_string(out.join("session/ksmserver_1")).unwrap(), TRIAGE_SESSION);
    assert_eq!(names(&out.join("session")), ["ksmserver_1"], "no backup was written there");
}

#[tokio::test]
async fn an_autostart_file_in_a_folder_that_leads_outside_the_home_is_not_removed() {
    let w = world();
    let out = config_outside(&w);
    let o = run(&w, vec![autostart_item(&w.env.home.join(".config/autostart"))], &[]).await;
    assert!(matches!(&o[0], Outcome::Skipped { why, .. } if why.contains("outside your home folder")), "{o:?}");
    assert_eq!(names(&out.join("autostart")), ["helper.desktop"]);
}

#[tokio::test]
async fn a_backup_is_never_written_through_a_link_at_its_name() {
    let w = world();
    let auto = w.env.home.join(".config/autostart");
    std::fs::create_dir_all(&auto).unwrap();
    std::fs::write(auto.join("helper.desktop"), DESKTOP).unwrap();
    // Dangling links at the backup names of this second and the next two, to a file outside.
    let now = chrono::Local::now();
    let target = w.root.join("outside/planted");
    for s in 0..3 {
        let stamp = (now + chrono::Duration::seconds(s)).format("%Y%m%d-%H%M%S");
        symlink(&target, auto.join(format!("helper.desktop.kagent-bak-{stamp}"))).unwrap();
    }
    let o = run(&w, vec![autostart_item(&auto)], &[]).await;
    assert!(matches!(&o[0], Outcome::Done { .. }), "{o:?}");
    assert!(!target.exists(), "nothing was created through a link");
    let baks: Vec<PathBuf> = std::fs::read_dir(&auto).unwrap().flatten().map(|e| e.path()).filter(|p| !std::fs::symlink_metadata(p).unwrap().file_type().is_symlink()).collect();
    assert_eq!(baks.len(), 1, "{baks:?}");
    assert_eq!(std::fs::read_to_string(&baks[0]).unwrap(), DESKTOP);
}

#[tokio::test]
async fn a_cache_or_a_trash_that_leads_outside_the_home_is_not_used() {
    let w = world();
    let outside = w.root.join("outside");
    std::fs::create_dir_all(outside.join("cache/pip")).unwrap();
    std::fs::write(outside.join("cache/pip/precious"), "x").unwrap();
    symlink(outside.join("cache"), w.env.home.join(".cache")).unwrap();
    let item = |w: &World| Item::TrashPath { path: w.env.home.join(".cache/pip"), expected_parent: w.env.home.join(".cache"), bytes: 1, kind: TrashKind::Cache };
    let o = run(&w, vec![item(&w)], &[]).await;
    assert!(matches!(&o[0], Outcome::Skipped { why, .. } if why.contains("outside your home folder")), "{o:?}");
    assert!(outside.join("cache/pip/precious").exists());
    // A real cache, but the trash folder is a link out of the home folder.
    std::fs::remove_file(w.env.home.join(".cache")).unwrap();
    std::fs::create_dir_all(w.env.home.join(".cache/pip")).unwrap();
    std::fs::create_dir_all(w.env.home.join(".local/share")).unwrap();
    std::fs::create_dir_all(outside.join("Trash")).unwrap();
    symlink(outside.join("Trash"), &w.env.trash).unwrap();
    let o = run(&w, vec![item(&w)], &[]).await;
    assert!(matches!(&o[0], Outcome::Skipped { why, .. } if why.contains("trash folder")), "{o:?}");
    assert!(w.env.home.join(".cache/pip").is_dir() && names(&outside.join("Trash")).is_empty());
}

#[tokio::test]
async fn a_trashinfo_is_never_written_through_a_link_at_its_name() {
    let w = world();
    std::fs::create_dir_all(w.env.home.join(".cache/pip")).unwrap();
    std::fs::create_dir_all(w.env.trash.join("info")).unwrap();
    let planted = w.root.join("outside/planted");
    symlink(&planted, w.env.trash.join("info/pip.trashinfo")).unwrap();
    let o = run(&w, vec![Item::TrashPath { path: w.env.home.join(".cache/pip"), expected_parent: w.env.home.join(".cache"), bytes: 1, kind: TrashKind::Cache }], &[]).await;
    assert!(matches!(&o[0], Outcome::Done { .. }), "{o:?}");
    assert!(!planted.exists() && w.env.trash.join("files/pip.1").is_dir() && w.env.trash.join("info/pip.1.trashinfo").is_file());
}

#[tokio::test]
async fn a_fix_records_the_folder_its_undo_stays_in() {
    let w = world();
    let sess = w.env.home.join(".config/session");
    std::fs::create_dir_all(&sess).unwrap();
    std::fs::write(sess.join("ksmserver_1"), TRIAGE_SESSION).unwrap();
    let o = run(&w, vec![session_item(&sess)], &[]).await;
    assert!(matches!(&o[0], Outcome::Done { .. }), "{o:?}");
    let c = w.journal.list(1).remove(0);
    let real = sess.canonicalize().unwrap();
    assert_eq!(c.undo.as_ref().unwrap()["root"], serde_json::json!(real), "{:?}", c.undo);
    // The file swapped for a link to a file in the same folder: the undo is refused and stays possible.
    let other = sess.join("other");
    std::fs::write(&other, "mine").unwrap();
    std::fs::remove_file(sess.join("ksmserver_1")).unwrap();
    symlink(&other, sess.join("ksmserver_1")).unwrap();
    let r = run_undo_in(&w.ctx, &c.id, &w.env.home, &w.env.crash_dir).await.unwrap();
    assert!(r.is_error && r.content.contains("is a link now"), "{}", r.content);
    assert_eq!((std::fs::read_to_string(&other).unwrap().as_str(), w.journal.get(&c.id).unwrap().status), ("mine", ChangeStatus::Applied));
}
