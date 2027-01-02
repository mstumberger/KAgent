//! The day files of the time tracker (backup.md section 3.3): they go in, nothing else of their folder does, and restore puts them beside the
//! two folders and never into the owner's own.

use std::collections::BTreeMap;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::restore::restore;
use super::tests::{unpacked, Home, GO};
use super::tests_restore::{archive, file, link};
use super::*;

const DAY: &str = r#"{"date":"2026-11-03","rows":[{"start":"08:00","end":"09:30","issue":"KA-31","comment":"made up"}]}"#;
const OTHER: &str = "not-a-time-file-of-the-tracker";

/// A home whose setting names `<home>/hours`.
fn home() -> (Home, PathBuf) {
    let h = Home::new();
    let folder = h.dir.path().join("hours");
    h.put("config/settings.json", &json!({"tracker": {"worklog": {"folder": folder}}}).to_string());
    (h, folder)
}

/// Every name below `dir` with its bytes, or where a link leads.
fn listing(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let (p, m) = (e.path(), e.path().symlink_metadata().unwrap());
        if m.is_dir() {
            out.extend(listing(&p));
        } else if m.is_symlink() {
            out.insert(p.clone(), std::fs::read_link(&p).unwrap().to_string_lossy().into_owned().into_bytes());
        } else {
            out.insert(p.clone(), std::fs::read(&p).unwrap());
        }
    }
    out
}

fn worklog(names: impl Iterator<Item = String>) -> Vec<String> {
    names.filter(|n| n.starts_with("worklog")).collect()
}

#[test]
fn the_day_files_go_in_and_nothing_else_of_their_folder() {
    let (h, folder) = home();
    h.put("hours/November/2026-11-03.json", DAY);
    h.put("hours/2025/2025-01-02.json", DAY);
    // What the tracker does not read there: other files, a name that is no date, a day file at the top or deeper.
    for other in ["November/notes.txt", "November/2026-13-40.json", "November/2026-11-03.json.bak", "2026-11-04.json", "November/deep/2026-11-05.json", "private/letter.txt"] {
        h.put(&format!("hours/{other}"), OTHER);
    }
    let away = h.put("elsewhere/2026-11-06.json", OTHER);
    symlink(&away, folder.join("November/2026-11-06.json")).unwrap();
    symlink(away.parent().unwrap(), folder.join("December")).unwrap();
    let before = listing(&folder);

    let made = h.make().unwrap();
    let got = unpacked(&made.file);
    assert_eq!(worklog(got.keys().cloned()), ["worklog/2025/2025-01-02.json", "worklog/November/2026-11-03.json"]);
    assert_eq!(got["worklog/November/2026-11-03.json"], DAY.as_bytes());
    assert!(got.values().all(|b| !String::from_utf8_lossy(b).contains(OTHER)), "a file that is no day file is in the backup");
    let l = &made.manifest.lists;
    let links: Vec<&str> = l.links_out.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(links, ["worklog/December", "worklog/November/2026-11-06.json"]);
    assert!(l.unreadable.is_empty(), "{:?}", l.unreadable);
    let said = report::made(&made);
    assert!(said.contains(&folder.display().to_string()) && said.contains("2 day files"), "{said}");
    let dry = report::would(&collect::collect(&h.paths, false), &h.to());
    assert!(dry.contains(&folder.display().to_string()) && dry.contains("2 day files") && dry.contains("worklog/November"), "{dry}");

    let r = restore(&h.paths, &made.file, &h.dir.path().join("back"), None, &Stop(&GO)).unwrap();
    assert_eq!(std::fs::read_to_string(r.into.join("worklog/November/2026-11-03.json")).unwrap(), DAY);
    assert_eq!(std::fs::read_to_string(r.into.join("worklog/2025/2025-01-02.json")).unwrap(), DAY);
    assert_eq!(listing(&folder), before, "the owner's folder is only read");
    let said = report::restored(&r, &h.paths);
    assert!(said.contains("2 day files") && said.contains(&r.into.join("worklog").display().to_string()) && said.contains(&folder.display().to_string()), "{said}");
}

#[test]
fn a_folder_that_is_not_there_is_named_and_one_that_is_not_set_is_not() {
    let (h, folder) = home();
    h.put("data/alerts.json", "[]");
    let made = h.make().unwrap();
    let bad: Vec<&str> = made.manifest.lists.unreadable.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(bad, ["worklog"], "exit 3: the time files should be in it and are not");
    assert!(report::made(&made).contains(&folder.display().to_string()));
    assert!(unpacked(&made.file).contains_key("data/alerts.json"), "the rest is made");

    for unset in [json!({}), json!({"tracker": {"worklog": {"folder": ""}}}), json!({"tracker": {"worklog": {"folder": "relative/hours"}}})] {
        h.put("config/settings.json", &unset.to_string());
        let made = h.make().unwrap();
        assert!(made.manifest.lists.unreadable.is_empty() && !report::made(&made).contains("Time files"), "{unset}");
    }
}

#[test]
fn a_folder_inside_kagents_own_is_walked_once() {
    let h = Home::new();
    h.put("config/settings.json", &json!({"tracker": {"worklog": {"folder": h.paths.data.join("hours")}}}).to_string());
    h.put("data/hours/November/2026-11-03.json", DAY);
    let made = h.make().unwrap();
    let names: Vec<String> = made.manifest.files.iter().map(|f| f.path.clone()).filter(|p| p.contains("2026-11-03")).collect();
    assert_eq!(names, ["data/hours/November/2026-11-03.json"]);
}

#[test]
fn restore_takes_only_day_files_under_worklog() {
    let h = Home::new();
    let as_format = |format: u32, entries: &[super::tests_restore::Raw]| restore(&h.paths, &archive(&h, format, entries), &h.dir.path().join("back"), None, &Stop(&GO));
    let to = |entries: &[super::tests_restore::Raw]| as_format(2, entries);
    // Format 1 has no time files: a backup that says 1 and holds one was made by no KAgent.
    assert!(as_format(1, &[file("worklog/November/2026-11-03.json", DAY)]).is_err());
    assert!(!h.dir.path().join("back").exists());
    let cases = [
        ("another file", vec![file("worklog/November/notes.txt", "x")]),
        ("no folder", vec![file("worklog/2026-11-03.json", "x")]),
        ("too deep", vec![file("worklog/a/b/2026-11-03.json", "x")]),
        ("no date", vec![file("worklog/November/2026-13-40.json", "x")]),
        ("a way up", vec![file("worklog/../2026-11-03.json", "x")]),
        ("a link", vec![link("worklog/November/2026-11-03.json", "/etc/passwd")]),
        ("a linked folder", vec![link("worklog/November", "/etc"), file("worklog/November/2026-11-03.json", "x")]),
    ];
    for (what, entries) in cases {
        assert!(to(&entries).is_err(), "{what}");
        assert!(!h.dir.path().join("back").exists(), "{what}: something was written");
    }
    let r = to(&[file("worklog/November/2026-11-03.json", DAY)]).unwrap();
    assert_eq!(std::fs::read_to_string(r.into.join("worklog/November/2026-11-03.json")).unwrap(), DAY);
}

/// A KAgent that reads format 1 only refuses the name `worklog/...`; told format 2 it says "use a newer one" (`check::head`).
#[test]
fn a_backup_says_format_2_only_when_it_holds_day_files() {
    let (h, _) = home();
    h.put("data/alerts.json", "[]");
    h.put("hours/November/2026-11-03.json", DAY);
    let with = h.make().unwrap();
    assert_eq!(with.manifest.head.format, 2);
    std::fs::remove_dir_all(h.dir.path().join("hours/November")).unwrap();
    assert_eq!(h.make().unwrap().manifest.head.format, 1, "no day file: every KAgent that reads backups reads it");
    h.put("config/settings.json", "{}");
    assert_eq!(h.make().unwrap().manifest.head.format, 1);
    assert_eq!((manifest::format_of(["config/a", "data/worklog/x"].into_iter()), manifest::format_of(["config/a", "worklog/November/2026-11-03.json"].into_iter())), (1, 2));
}

#[test]
fn a_folder_inside_kagents_own_is_counted_where_it_is() {
    let h = Home::new();
    let folder = h.paths.data.join("hours");
    h.put("config/settings.json", &json!({"tracker": {"worklog": {"folder": folder}}}).to_string());
    h.put("data/hours/November/2026-11-03.json", DAY);
    h.put("data/hours/November/2026-11-04.json", DAY);
    h.put("data/hours/November/notes.txt", OTHER);
    let made = h.make().unwrap();
    assert_eq!((made.worklog_inside, made.manifest.head.format), (Some(2), 1));
    let said = report::made(&made);
    assert!(said.contains("2 day files") && said.contains("inside KAgent's own folders") && !said.contains("0 day files"), "{said}");
    let dry = report::would(&collect::collect(&h.paths, false), &h.to());
    assert!(dry.contains("2 day files") && !dry.contains("0 day files"), "{dry}");
}

#[test]
fn settings_that_cannot_be_read_are_named_and_not_taken_for_no_folder() {
    let (h, _) = home();
    h.put("hours/November/2026-11-03.json", DAY);
    let named = |h: &Home| {
        let made = h.make().unwrap();
        let why: Vec<String> = made.manifest.lists.unreadable.iter().filter(|l| l.path == "config/settings.json").map(|l| l.why.clone()).collect();
        (why, worklog(made.manifest.files.iter().map(|f| f.path.clone())).len())
    };
    assert_eq!(named(&h), (vec![], 1), "readable: nothing is said");
    // Not JSON.
    h.put("config/settings.json", "{\"tracker\": ");
    let (why, files) = named(&h);
    assert!(why.len() == 1 && why[0].contains("no time file is in the backup") && why[0].contains("not valid JSON") && files == 0, "{why:?}");
    // Larger than what is read.
    std::fs::write(h.paths.config.join("settings.json"), vec![b' '; (16 << 20) + 1]).unwrap();
    let (why, _) = named(&h);
    assert!(why.len() == 1 && why[0].contains("larger than 16 MB"), "{why:?}");
    // A link: not followed.
    let real = h.put("elsewhere/settings.json", &json!({"tracker": {"worklog": {"folder": h.dir.path().join("hours")}}}).to_string());
    std::fs::remove_file(h.paths.config.join("settings.json")).unwrap();
    symlink(&real, h.paths.config.join("settings.json")).unwrap();
    let (why, files) = named(&h);
    // (The walk of the folder names the link too.)
    assert!(why.iter().any(|w| w.contains("no time file is in the backup") && w.contains("cannot be opened as a plain file")) && files == 0, "{why:?}");
    // No settings at all is no fault.
    std::fs::remove_file(h.paths.config.join("settings.json")).unwrap();
    assert_eq!(named(&h), (vec![], 0));
}

#[test]
fn the_report_of_a_restore_says_that_a_trial_run_writes_into_the_folder_of_now() {
    let (h, folder) = home();
    h.put("hours/November/2026-11-03.json", DAY);
    let made = h.make().unwrap();
    let r = restore(&h.paths, &made.file, &h.dir.path().join("back"), None, &Stop(&GO)).unwrap();
    let said = report::restored(&r, &h.paths);
    let (run, warned) = (said.find("kagentd serve").unwrap(), said.find("a KAgent started on the copy writes there").unwrap());
    assert!(run < warned && said[warned - 200..warned].contains(&folder.display().to_string()), "{said}");
    // A backup whose settings name no folder says nothing of it.
    h.put("config/settings.json", "{}");
    let made = h.make().unwrap();
    let r = restore(&h.paths, &made.file, &h.dir.path().join("back2"), None, &Stop(&GO)).unwrap();
    assert!(!report::restored(&r, &h.paths).contains("writes there"));
}

/// The folder lies in a part of the data a backup leaves out: the hours are not in it, and that is a fault (exit 3), not "0 day files".
#[test]
fn a_folder_in_a_part_a_backup_leaves_out_is_named_as_a_fault() {
    let h = Home::new();
    let folder = h.paths.data.join("research/hours");
    h.put("config/settings.json", &json!({"tracker": {"worklog": {"folder": folder}}}).to_string());
    h.put("data/research/hours/November/2026-11-03.json", DAY);
    h.put("data/research/hours/November/2026-11-04.json", DAY);
    let made = h.make().unwrap();
    let why: Vec<&str> = made.manifest.lists.unreadable.iter().filter(|l| l.path == "worklog").map(|l| l.why.as_str()).collect();
    assert!(why.len() == 1 && why[0].contains("leaves out") && why[0].contains("2 of its 2 day files are not in the backup"), "{:?}", made.manifest.lists.unreadable);
    let said = report::made(&made);
    assert!(said.contains("NOT in it, although it should be") && !said.contains("whole"), "{said}");
    // A linked month folder in a time folder that is in the backup is no such fault: it is named under the links.
    let h = Home::new();
    let folder = h.paths.data.join("hours");
    h.put("config/settings.json", &json!({"tracker": {"worklog": {"folder": folder}}}).to_string());
    h.put("data/hours/November/2026-11-03.json", DAY);
    h.put("elsewhere/December/2026-12-01.json", DAY);
    symlink(h.dir.path().join("elsewhere/December"), folder.join("December")).unwrap();
    let made = h.make().unwrap();
    assert!(!made.manifest.lists.unreadable.iter().any(|l| l.why.contains("leaves out")), "{:?}", made.manifest.lists.unreadable);
}

/// The folder of the time files cannot be read: a fault with the reason, not "0 day files".
#[test]
fn a_folder_of_time_files_that_cannot_be_read_is_named_as_a_fault() {
    use std::os::unix::fs::PermissionsExt;
    let h = Home::new();
    let folder = h.paths.data.join("research/hours");
    h.put("config/settings.json", &json!({"tracker": {"worklog": {"folder": folder}}}).to_string());
    h.put("data/research/hours/November/2026-11-03.json", DAY);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o000)).unwrap();
    let made = h.make();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap(); // not a program: a folder is opened again
    let made = made.unwrap();
    let why: Vec<&str> = made.manifest.lists.unreadable.iter().filter(|l| l.path == "worklog").map(|l| l.why.as_str()).collect();
    assert!(why.len() == 1 && why[0].contains("the folder of the time files") && !why[0].contains("leaves out"), "{:?}", made.manifest.lists.unreadable);
    assert!(!report::made(&made).contains("whole"));
}

/// A mailbox watch's mark of where its password was kept is left out with the keys and is not named as a key to enter again.
#[test]
fn the_mark_of_a_watchs_password_is_not_a_key_to_enter_again() {
    let h = Home::new();
    h.put("config/mail-watch-w1.secret", "me\npw");
    h.put("config/mail-watch-w1-kept.secret", "file");
    // Only that one name: another secret that happens to end the same way is a key.
    h.put("config/other-kept.secret", "a key");
    let made = h.make().unwrap();
    let said = report::made(&made);
    assert!(said.contains("mail-watch-w1.secret") && said.contains("other-kept.secret") && !said.contains("w1-kept.secret"), "{said}");
    let r = restore(&h.paths, &made.file, &h.dir.path().join("back"), None, &Stop(&GO)).unwrap();
    let said = report::restored(&r, &h.paths);
    assert!(said.contains("mail-watch-w1.secret") && !said.contains("w1-kept.secret"), "{said}");
}

/// The tracker reads day files through a linked folder of any name: the hours behind one are named. A link that holds no day file is not.
#[test]
fn a_linked_folder_with_day_files_is_named_whatever_its_name() {
    let (h, folder) = home();
    h.put("hours/November/2026-11-03.json", DAY);
    h.put("elsewhere/old/2025-01-02.json", DAY);
    h.put("elsewhere/music/song.txt", OTHER);
    symlink(h.dir.path().join("elsewhere/old"), folder.join("archive-2025")).unwrap();
    symlink(h.dir.path().join("elsewhere/music"), folder.join("music")).unwrap();
    let made = h.make().unwrap();
    let links: Vec<&str> = made.manifest.lists.links_out.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(links, ["worklog/archive-2025"], "{:?}", made.manifest.lists.links_out);
}

/// Settings that are JSON and say nothing usable about the folder are named too.
#[test]
fn settings_of_another_shape_are_named() {
    let h = Home::new();
    for (text, word) in [("[]", "not a JSON object"), (r#"{"tracker": {"worklog": {"folder": 7}}}"#, "not a text"), (r#"{"tracker": {"worklog": {"folder": ["/a"]}}}"#, "not a text")] {
        h.put("config/settings.json", text);
        let found = collect::collect(&h.paths, false);
        let why: Vec<&str> = found.lists.unreadable.iter().filter(|l| l.path == "config/settings.json").map(|l| l.why.as_str()).collect();
        assert!(why.len() == 1 && why[0].contains(word) && why[0].contains("no time file is in the backup"), "{text}: {why:?}");
    }
    for fine in ["{}", r#"{"tracker": {"worklog": {"folder": ""}}}"#, r#"{"tracker": {"worklog": {}}}"#] {
        h.put("config/settings.json", fine);
        assert!(collect::collect(&h.paths, false).lists.unreadable.is_empty(), "{fine}");
    }
}
