//! What is never touched (docs/specs/health.md section 6), one test per rule, on temporary folders.

use std::path::{Path, PathBuf};

use super::collect::*;
use super::fix::*;
use super::fix_exec::*;
use super::model::*;
use super::samples::*;
use super::tests::{machine, test_env};
use super::tests_fix::*;

#[test]
fn only_ram_mounts_are_ram_roots() {
    let mounts = "sysfs /sys sysfs rw,nosuid 0 0\n/dev/nvme0n1p2 / ext4 rw,relatime 0 0\ntmpfs /tmp tmpfs rw,nosuid,nodev 0 0\ntmpfs /dev/shm tmpfs rw 0 0\ntmpfs /run/user/1000 tmpfs rw 0 0\nramfs /mnt/r ramfs rw 0 0\n";
    let ram = super::parse::parse_ram_mounts(mounts);
    assert_eq!(ram, ["/tmp", "/dev/shm", "/run/user/1000", "/mnt/r"].iter().map(PathBuf::from).collect::<Vec<_>>());
    assert!(!ram.contains(&PathBuf::from("/")), "a /tmp on disk is not scanned: the disk root is not RAM");
}

#[tokio::test]
async fn nothing_under_the_home_but_a_known_cache_is_ever_removed() {
    let w = world();
    let docs = w.env.home.join("Documents");
    let cache_root = w.env.home.join(".cache");
    let other = w.env.home.join(".local/share/app");
    for d in [&docs, &cache_root, &other] {
        std::fs::create_dir_all(d.join("keep")).unwrap();
    }
    let items = vec![
        Item::TrashPath { path: docs.clone(), expected_parent: w.env.home.clone(), bytes: 1, kind: TrashKind::Cache },
        Item::TrashPath { path: cache_root.clone(), expected_parent: w.env.home.clone(), bytes: 1, kind: TrashKind::Cache },
        Item::TrashPath { path: other.clone(), expected_parent: other.parent().unwrap().to_path_buf(), bytes: 1, kind: TrashKind::Cache },
        Item::TrashPath { path: docs.join("../Documents"), expected_parent: w.env.home.clone(), bytes: 1, kind: TrashKind::Cache },
        // a crash-report item may not point at a folder of the home either
        Item::TrashPath { path: docs.clone(), expected_parent: w.env.crash_dir.clone(), bytes: 1, kind: TrashKind::CrashReport },
        // nor may a RAM-backed delete
        Item::DeleteRam { path: docs.clone(), root: w.env.home.clone(), bytes: 1 },
        Item::DeleteRam { path: other.clone(), root: other.parent().unwrap().to_path_buf(), bytes: 1 },
    ];
    let out = run(&w, items, &[]).await;
    assert!(out.iter().all(skipped), "{out:?}");
    for d in [&docs, &cache_root, &other] {
        assert!(d.join("keep").exists());
    }
    assert!(!w.env.trash.exists(), "the trash was not even made");
    assert!(w.journal.list(5).is_empty());
}

#[tokio::test]
async fn a_dump_newer_than_the_limit_is_kept_unless_that_exact_file_was_named() {
    let w = world();
    let (old, new, other_new) = (w.env.crash_dir.join("_usr_bin_old.1000.crash"), w.env.crash_dir.join("_usr_bin_new.1000.crash"), w.env.crash_dir.join("_usr_bin_other.1000.crash"));
    for p in [&old, &new, &other_new] {
        std::fs::write(p, vec![0u8; 4096]).unwrap();
    }
    age(&old, 30 * 86_400);
    let facts_rows = collect_crash_reports(&w.env);
    let mut f = super::tests_group::empty_facts();
    f.crash_reports = facts_rows;
    // the plan itself: only the old one, and with the new one named, that one too
    let (p, _) = plan_fix("disk:crash-reports", &f, &w.env, &[]).unwrap();
    assert_eq!(p.items.len(), 1);
    let (p2, _) = plan_fix("disk:crash-reports", &f, &w.env, std::slice::from_ref(&new)).unwrap();
    assert_eq!(p2.items.len(), 2);
    // execution checks again: an item for a new file that was not named is refused even if a plan holds it
    let item = |p: &Path| Item::TrashPath { path: p.to_path_buf(), expected_parent: w.env.crash_dir.clone(), bytes: 4096, kind: TrashKind::CrashReport };
    let out = run(&w, vec![item(&old), item(&new), item(&other_new)], &[]).await;
    assert!(matches!(out[0], Outcome::Done { .. }) && skipped(&out[1]) && skipped(&out[2]), "{out:?}");
    assert!(new.exists() && other_new.exists() && !old.exists());
    let out = run(&w, vec![item(&new), item(&other_new)], std::slice::from_ref(&new)).await;
    assert!(matches!(out[0], Outcome::Done { .. }) && skipped(&out[1]), "only the named one: {out:?}");
    assert!(!new.exists() && other_new.exists());
}

#[tokio::test]
async fn a_folder_a_live_process_holds_is_never_touched() {
    let w = world();
    let ram = w.root.join("tmp");
    let (held_cwd, held_map, free) = (ram.join("puppeteer_dev_a"), ram.join("puppeteer_dev_b"), ram.join("puppeteer_dev_c"));
    for d in [&held_cwd, &held_map, &free] {
        std::fs::create_dir_all(d.join("sub")).unwrap();
    }
    let proc = w.root.join("proc");
    std::fs::create_dir_all(proc.join("42")).unwrap();
    std::os::unix::fs::symlink(held_cwd.join("sub"), proc.join("42/cwd")).unwrap();
    std::fs::create_dir_all(proc.join("43")).unwrap();
    std::fs::write(proc.join("43/maps"), format!("7f00-7f01 r--p 00000000 08:01 99     {}/sub/lib.so\n", held_map.display())).unwrap();
    let item = |p: &Path| Item::DeleteRam { path: p.to_path_buf(), root: ram.clone(), bytes: 4096 };
    // the planning leaves them out ...
    let holders = super::procfs::Holders::read(&proc);
    let rows = super::procfs::read_ram_entries(std::slice::from_ref(&ram), &holders, super::procfs::within(5));
    let free_names: Vec<_> = super::group::removable_ram(&rows, w.env.uid, None).iter().map(|e| e.path.file_name().unwrap().to_string_lossy().to_string()).collect();
    assert_eq!(free_names, vec!["puppeteer_dev_c"]);
    // ... and the execution checks again, whatever the plan says
    let out = run(&w, vec![item(&held_cwd), item(&held_map), item(&free)], &[]).await;
    assert!(skipped(&out[0]) && skipped(&out[1]) && matches!(out[2], Outcome::Done { freed: 4096, .. }), "{out:?}");
    assert!(held_cwd.join("sub").exists() && held_map.join("sub").exists() && !free.exists());
    if let Outcome::Skipped { why, .. } = &out[0] {
        assert!(why.contains("pid 42"), "{why}");
    }
    // a deletion in RAM is journaled without an undo, and says so
    let c = w.journal.list(1).remove(0);
    assert!(c.undo.is_none() && c.note.unwrap().contains("not undoable"));
}

#[tokio::test]
async fn a_leftover_must_match_a_pattern_be_the_owners_and_not_be_a_symlink() {
    let w = world();
    let ram = w.root.join("tmp");
    let outside = w.root.join("outside");
    std::fs::write(outside.join("precious"), "x").unwrap();
    // a symlink with a leftover's name that leads outside
    std::os::unix::fs::symlink(&outside, ram.join("puppeteer_dev_link")).unwrap();
    // a real leftover with a symlink inside it that leads outside
    let real = ram.join("puppeteer_dev_real");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&outside, real.join("inner")).unwrap();
    // a folder with an unknown name
    let unknown = ram.join("my-notes");
    std::fs::create_dir(&unknown).unwrap();
    let item = |p: &Path| Item::DeleteRam { path: p.to_path_buf(), root: ram.clone(), bytes: 1 };
    let out = run(&w, vec![item(&ram.join("puppeteer_dev_link")), item(&real), item(&unknown)], &[]).await;
    assert!(skipped(&out[0]), "the symlink is not followed: {out:?}");
    assert!(matches!(out[1], Outcome::Done { .. }), "{out:?}");
    assert!(skipped(&out[2]), "an unknown name stays");
    assert!(outside.join("precious").exists(), "nothing outside was touched");
    assert!(ram.join("puppeteer_dev_link").exists() && unknown.exists() && !real.exists());
    // another owner's folder
    let theirs = ram.join("playwright_x");
    std::fs::create_dir(&theirs).unwrap();
    let mut other = w.env.clone();
    other.uid += 1;
    let out = execute(&plan(vec![item(&theirs)]), &other, &w.ctx, &Rec(Default::default()), &[]).await;
    assert!(skipped(&out[0]) && theirs.exists());
    // a root that is not a RAM root
    let disk = w.root.join("home/data");
    std::fs::create_dir_all(disk.join("puppeteer_dev_d")).unwrap();
    let out = run(&w, vec![Item::DeleteRam { path: disk.join("puppeteer_dev_d"), root: disk.clone(), bytes: 1 }], &[]).await;
    assert!(skipped(&out[0]) && disk.join("puppeteer_dev_d").exists());
}

#[tokio::test]
async fn a_cache_that_is_a_symlink_leading_outside_is_not_followed() {
    let w = world();
    let outside = w.root.join("outside");
    std::fs::write(outside.join("precious"), "x").unwrap();
    std::fs::create_dir_all(w.env.home.join(".cache")).unwrap();
    std::os::unix::fs::symlink(&outside, w.env.home.join(".cache/pip")).unwrap();
    let out = run(&w, vec![Item::TrashPath { path: w.env.home.join(".cache/pip"), expected_parent: w.env.home.join(".cache"), bytes: 1, kind: TrashKind::Cache }], &[]).await;
    assert!(skipped(&out[0]), "{out:?}");
    assert!(outside.join("precious").exists() && std::fs::symlink_metadata(w.env.home.join(".cache/pip")).is_ok());
    // a session file that is a symlink to a file elsewhere is not edited
    let sess = w.env.home.join(".config/session");
    std::fs::create_dir_all(&sess).unwrap();
    std::fs::write(outside.join("real-session"), TRIAGE_SESSION).unwrap();
    std::os::unix::fs::symlink(outside.join("real-session"), sess.join("ksmserver_x")).unwrap();
    let it = Item::RemoveSession { file: sess.join("ksmserver_x"), expected_parent: sess.clone(), groups: vec![("1".into(), "x".into())] };
    assert!(skipped(&run(&w, vec![it], &[]).await[0]));
    assert_eq!(std::fs::read_to_string(outside.join("real-session")).unwrap(), TRIAGE_SESSION);
}

#[tokio::test]
async fn a_root_command_is_never_executed_only_shown() {
    let w = world();
    // the runner of the module refuses root, installed or not
    let r = ExecRunner::new(&w.ctx);
    for argv in [vec!["sudo", "true"], vec!["pkexec", "true"], vec!["env", "sudo", "true"], vec!["sh", "-c", "sudo true"]] {
        let ran = r.run(&argv).await;
        assert!(matches!(&ran, Ran::Failed { text, .. } if text.contains("never run")), "{argv:?}: {ran:?}");
    }
    // a unit name that smuggles a command is dropped; what runs is a systemctl --user line
    let rec = Rec(Default::default());
    let out = execute(&plan(vec![Item::ResetUserUnits { units: vec!["a.service".into(), "b; sudo rm -rf /".into(), "c d.service".into()] }]), &w.env, &w.ctx, &rec, &[]).await;
    assert!(matches!(out[0], Outcome::Done { .. }));
    let calls = rec.0.lock().unwrap().clone();
    assert_eq!(calls, vec![vec!["systemctl".to_string(), "--user".into(), "reset-failed".into(), "a.service".into()]]);
    assert!(calls.iter().all(|c| !crate::health::guard::is_root_program(c)));
    // the root commands exist only as text in the report, and the plan has no command in it
    let m = machine(Some(Ran::Out(triage_json(w.env.now))), "", "8M", None, None);
    let (report, _) = super::scan_with(&m, &w.env, ALL_AREAS).await;
    let c = report.causes.iter().find(|c| c.id == "crash:jcef_helper").unwrap();
    assert!(c.actions.iter().any(|a| matches!(a, Action::OwnerCommand { commands } if commands.iter().all(|k| k.root && k.text.contains("sudo")))));
    // and no source of the module can ask for root
    for (name, src) in [("collect", include_str!("collect.rs")), ("fix", include_str!("fix.rs")), ("fix_exec", include_str!("fix_exec.rs")), ("trash", include_str!("trash.rs")), ("procfs", include_str!("procfs.rs")), ("group", include_str!("group.rs"))] {
        assert!(!src.contains(concat!(".privil", "eged(")), "{name} asks for root");
        assert!(!src.contains(concat!("std::process", "::")) && !src.contains(concat!("Command", "::new")), "{name} starts a program outside the exec helper");
    }
}

#[tokio::test]
async fn container_volumes_are_not_touched_and_the_container_cause_is_not_done_by_kagent() {
    let w = world();
    let mut f = super::tests_group::empty_facts();
    f.containers = Probe::ok("docker system df", super::parse::parse_container_df("docker", DOCKER_DF).unwrap());
    let causes = super::group::group_causes(&f, &w.env);
    let c = causes.iter().find(|c| c.id == "disk:containers").unwrap();
    assert!(!c.has_no_root(), "KAgent runs none of it");
    assert!(plan_fix("disk:containers", &f, &w.env, &[]).is_err());
    let shown = super::render::render_cause(c);
    assert!(shown.contains("docker builder prune") && !shown.contains("volume prune") && !shown.contains("--volumes"), "{shown}");
}

#[test]
fn the_fix_tool_never_takes_all() {
    use crate::tools::health::is_all;
    assert!(is_all("all") && is_all("") && is_all("*"));
    assert!(plan_fix("all", &super::tests_group::empty_facts(), &test_env(Path::new("/x")), &[]).is_err());
}
