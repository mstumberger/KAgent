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
    let to = |entries: &[super::tests_restore::Raw]| restore(&h.paths, &archive(&h, 1, entries), &h.dir.path().join("back"), None, &Stop(&GO));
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
