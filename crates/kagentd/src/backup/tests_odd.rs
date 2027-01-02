//! What is rare (backup.md sections 3.4 and 4): no room, a file that goes while the backup reads, what is no file, a name that cannot be
//! stored. And what the reports say about what stays out (sections 1, 3.3 and 7).

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;

use chrono::Utc;

use super::make::Made;
use super::manifest::{Head, FORMAT, HEAD, MANIFEST};
use super::restore::restore;
use super::tests::{names_in, unpacked, verified, Home, GO};
use super::*;

#[test]
fn a_home_larger_than_the_free_space_is_refused_and_no_file_is_made() {
    let h = Home::new();
    h.put("data/sessions/s.jsonl", "{}\n");
    let df = std::process::Command::new("df").arg("-Pk").arg(h.dir.path()).output().unwrap();
    let free_mb = crate::local_models::pull::parse_df_free_mb(&String::from_utf8_lossy(&df.stdout)).expect("df says how much is free");
    // Files with a size and no content: together more than the disk has free, and they take none of it.
    let mut left = (free_mb << 20) + (1 << 30);
    for n in 0.. {
        if left == 0 {
            break;
        }
        let part = left.min(1 << 40);
        std::fs::File::create(h.paths.data.join(format!("sessions/large-{n}.dat"))).unwrap().set_len(part).unwrap();
        left -= part;
    }
    let why = h.make().err().unwrap();
    assert!(why.contains("MB free and") && why.contains("are needed"), "{why}");
    assert!(names_in(&h.to()).is_empty(), "refused before anything was written: {:?}", names_in(&h.to()));
    // The same home without them is made.
    for e in std::fs::read_dir(h.paths.data.join("sessions")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("large-")) {
        std::fs::remove_file(e.path()).unwrap();
    }
    assert!(h.make().is_ok());
}

#[test]
fn a_file_deleted_after_the_walk_is_named_and_the_backup_is_good() {
    let h = Home::new();
    h.put("data/alerts.json", "[]");
    let gone = h.put("data/sessions/gone.jsonl", "{}\n");
    let db = h.paths.data.join("usage.sqlite");
    rusqlite::Connection::open(&db).unwrap().execute_batch("create table t(x); insert into t values (7);").unwrap();
    let found = collect::collect(&h.paths, false);
    assert_eq!(found.items.len(), 3);
    std::fs::remove_file(&gone).unwrap();
    std::fs::remove_file(&db).unwrap();
    let work = h.dir.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let head = Head { format: FORMAT, version: "0".into(), commit: "x".into(), created_at: chrono::SubsecRound::trunc_subsecs(Utc::now(), 0), with_keys: false };
    let (manifest, bytes) = write::write(Vec::new(), &head, found, None, &work, &Stop(&GO)).unwrap();
    assert_eq!(manifest.lists.vanished, ["data/sessions/gone.jsonl", "data/usage.sqlite"]);
    assert!(manifest.lists.unreadable.is_empty(), "deleted is not unreadable: exit 0");
    assert_eq!(manifest.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["data/alerts.json"]);
    let file = h.dir.path().join("kagent-20270101T000000Z.tar.gz");
    std::fs::write(&file, &bytes).unwrap();
    assert_eq!(verified(&file).as_ref(), Ok(&manifest));
    let made = Made { file, bytes: bytes.len() as u64, manifest, audit: Ok(0), removed: Vec::new(), warnings: Vec::new(), same_disk: false, models: "~/models".into(), worklog: None, worklog_inside: None };
    let said = report::made(&made);
    assert!(said.contains("Deleted while the backup was made") && said.contains("data/sessions/gone.jsonl") && said.contains("data/usage.sqlite"), "{said}");
}

#[test]
fn a_socket_and_a_pipe_stay_out_and_a_name_that_is_not_utf8_is_named() {
    let h = Home::new();
    h.put("data/sessions/s.jsonl", "{}\n");
    let sessions = h.paths.data.join("sessions");
    let _socket = std::os::unix::net::UnixListener::bind(sessions.join("live.sock")).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(sessions.join("pipe")).status().unwrap().success());
    std::fs::write(sessions.join(OsStr::from_bytes(b"caf\xe9.json")), "{}").unwrap();
    let made = h.make().unwrap();
    assert_eq!(unpacked(&made.file).keys().map(String::as_str).collect::<Vec<_>>(), ["data/sessions/s.jsonl", HEAD, MANIFEST]);
    let l = &made.manifest.lists;
    let out: Vec<(&str, &str)> = l.left_out.iter().map(|l| (l.path.as_str(), l.why.as_str())).collect();
    assert_eq!(out, [("data/sessions/live.sock", "not a file: a socket, a pipe or a device"), ("data/sessions/pipe", "not a file: a socket, a pipe or a device")]);
    assert_eq!(l.unreadable.len(), 1, "exit 3: {:?}", l.unreadable);
    assert!(l.unreadable[0].path.starts_with("data/sessions/caf") && l.unreadable[0].why.contains("name cannot be stored"), "{:?}", l.unreadable);
    let said = report::made(&made);
    assert!(said.contains("NOT in it, although it should be") && said.contains("data/sessions/caf"), "{said}");
    assert!(verified(&made.file).is_ok());
    let dry = report::would(&collect::collect(&h.paths, false), &h.to());
    assert!(dry.contains("data/sessions/pipe: not a file") && dry.contains("data/sessions/live.sock: not a file"), "{dry}");
}

#[test]
fn a_dry_run_names_what_is_dropped_and_both_reports_name_the_models_folder() {
    let h = Home::new();
    h.put("config/settings.json", r#"{"models":{"dir":"/made/up/models"}}"#);
    h.put("config/token", "made-up-token");
    h.put("data/logs/x.log", "x");
    h.put("data/screenshots/a.png", "x");
    h.put("data/sessions/s.jsonl", "{}\n");
    h.put("data/sessions/s.jsonl.tmp", "x");
    h.put("data/llama/big.gguf", "x");
    let dry = report::would(&collect::collect(&h.paths, false), &h.to());
    for said in ["Left out:", "data/logs: made again by itself", "data/screenshots: ", "data/sessions/s.jsonl.tmp: ", "the models folder /made/up/models", "Keys left out: config/token", "data/llama"] {
        assert!(dry.contains(said), "{said}: {dry}");
    }
    assert!(!dry.contains("config/token: ") && !dry.contains("data/llama: "), "a key and a download are said once: {dry}");
    assert!(!h.to().exists(), "a dry run makes nothing");
    assert!(report::made(&h.make().unwrap()).contains("the models folder /made/up/models"));
    // Not set: the default folder.
    h.put("config/settings.json", "{}");
    assert!(report::would(&collect::collect(&h.paths, false), &h.to()).contains("the models folder ~/models"));
    assert!(report::made(&h.make().unwrap()).contains("the models folder ~/models"));
    // More dropped entries than a screen takes: the number of the rest.
    for n in 0..30 {
        h.put(&format!("data/sessions/old-{n:02}.tmp"), "x");
    }
    let dry = report::would(&collect::collect(&h.paths, false), &h.to());
    assert!(dry.contains("old-00.tmp") && dry.contains("and 13 more\n"), "{dry}");
}

#[test]
fn restore_prints_every_link_and_where_it_leads() {
    let h = Home::new();
    std::fs::create_dir_all(h.paths.config.join("skills")).unwrap();
    for n in 0..45 {
        symlink(format!("/made/up/place-{n:02}"), h.paths.config.join(format!("skills/link-{n:02}"))).unwrap();
    }
    let made = h.make().unwrap();
    assert!(report::made(&made).contains("and 25 more"), "the list of a backup may be cut: it is all in the manifest");
    let r = restore(&h.paths, &made.file, &h.dir.path().join("back"), None, &Stop(&GO)).unwrap();
    let said = report::restored(&r, &h.paths);
    for n in 0..45 {
        assert!(said.contains(&format!("config/skills/link-{n:02}: /made/up/place-{n:02}\n")), "link {n} is not printed: {said}");
    }
    assert!(!said.contains(" more"), "{said}");
}

/// A name with a tab or an escape character: restore refuses such a name, so it never goes in. It is named (exit 3), and the backup
/// that was made can be restored.
#[test]
fn a_name_with_a_control_character_is_named_and_the_backup_can_be_restored() {
    let h = Home::new();
    h.put("data/sessions/s.jsonl", "{}\n");
    std::fs::write(h.paths.data.join("sessions/a\tb.json"), "{}").unwrap();
    std::fs::create_dir_all(h.paths.data.join("notes/esc\u{1b}[0m")).unwrap();
    std::fs::write(h.paths.data.join("notes/esc\u{1b}[0m/n.md"), "x").unwrap();
    let made = h.make().unwrap();
    let l = &made.manifest.lists;
    assert_eq!(l.unreadable.len(), 2, "exit 3: {:?}", l.unreadable);
    assert!(l.unreadable.iter().all(|u| u.why.contains("name cannot be stored") && !u.path.contains(char::is_control)), "{:?}", l.unreadable);
    assert!(made.manifest.files.iter().all(|f| !f.path.contains(char::is_control)));
    assert!(verified(&made.file).is_ok());
    let r = restore(&h.paths, &made.file, &h.dir.path().join("back"), None, &Stop(&GO)).unwrap();
    assert!(h.dir.path().join("back/data/sessions/s.jsonl").is_file(), "{}", report::restored(&r, &h.paths));
    // The same list with such a name in it is what restore refuses, and so does the check of a backup.
    let mut bad = made.manifest.clone();
    let mut entry = bad.files[0].clone();
    entry.path = "data/sessions/a\tb.json".into();
    bad.files.push(entry);
    assert!(super::restore::names(&bad).unwrap_err().contains("no backup of KAgent has"));
}

/// The check of a backup refuses a list with a name restore would refuse: a backup made by hand, or by an older KAgent, with a
/// tab in a name is not "good".
#[test]
fn the_check_of_a_backup_refuses_a_name_that_restore_would_refuse() {
    use super::tests_restore::{archive, file};
    let h = Home::new();
    let good = archive(&h, 1, &[file("data/sessions/s.jsonl", "{}")]);
    assert!(verified(&good).is_ok());
    let bad = archive(&h, 1, &[file("data/sessions/a\tb.json", "{}")]);
    let why = verified(&bad).unwrap_err().join("; ");
    assert!(why.contains("it could not be restored"), "{why}");
}

/// The archive library rewrites a link's name part by part (`//` and `.` parts are dropped): what was saved is still what was there.
#[test]
fn a_link_whose_target_has_a_double_slash_or_a_dot_part_is_backed_up_and_restored_as_written() {
    let h = Home::new();
    let targets = [
        "/made//up".to_string(),
        "./a/./b".to_string(),
        "a//b/../c".to_string(),
        // 150 bytes: it stays over 100 bytes without its `//`.
        format!("/made//{}", "a".repeat(143)),
        // 102 bytes that are 99 without `//` and `/.`: the library writes the shorter one.
        format!("/made//./{}", "b".repeat(93)),
    ];
    std::fs::create_dir_all(h.paths.config.join("skills")).unwrap();
    for (n, to) in targets.iter().enumerate() {
        symlink(to, h.paths.config.join(format!("skills/link-{n}"))).unwrap();
    }
    let made = h.make().expect("the backup passes its own check");
    assert!(verified(&made.file).is_ok());
    let r = restore(&h.paths, &made.file, &h.dir.path().join("back"), None, &Stop(&GO)).unwrap();
    for (n, to) in targets.iter().enumerate() {
        let got = std::fs::read_link(r.into.join(format!("config/skills/link-{n}"))).unwrap();
        assert_eq!(got.as_os_str(), OsStr::new(to), "link {n}");
    }
}

/// Only `//` and `.` parts are let pass: a link name that leads elsewhere than the list says is still a bad backup.
#[test]
fn a_link_that_leads_elsewhere_in_the_archive_is_still_wrong() {
    use super::tests_restore::{archive_saying, link};
    let h = Home::new();
    let listed = |in_archive: &str, in_list: &str| {
        let file = archive_saying(&h, 1, &[link("config/way", in_archive)], |list| list["files"][0]["target"] = in_list.into());
        verified(&file).map(|_| ()).map_err(|why| why.join("; "))
    };
    assert_eq!(listed("/made/up", "/made//./up"), Ok(()));
    for (in_archive, in_list) in [("/other/place", "/made/up"), ("made/up", "/made/up"), ("/made/up", "/made/x/../up"), ("/made/up", "/made/up/more")] {
        let why = listed(in_archive, in_list).expect_err(in_list);
        assert!(why.contains("config/way: is not what was saved"), "{in_archive} for {in_list}: {why}");
    }
}
