//! The carry-over of today's Always rules (allow-list.md section 7): a two-word prefix becomes exactly those words, a
//! rule that is not safe is listed as not carried over with the reason, other tools' rules stay, the old value is backed
//! up, a second start changes nothing.

use std::sync::Arc;

use kagent_core::allowlist::Pattern;
use kagent_core::permission::{AllowRule, PermissionMode};

use super::migrate::BACKUP;
use super::*;

fn rule(tool: &str, prefix: &str) -> AllowRule {
    AllowRule { tool: tool.into(), prefix: prefix.into() }
}

fn lit(v: &str) -> Pattern {
    Pattern::Literal { value: v.into() }
}

#[test]
fn a_two_word_rule_becomes_exactly_those_words_and_the_unsafe_ones_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let s = AllowStore::open(dir.path());
    let engine = Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![]));
    s.attach(engine.clone());
    let rules = vec![
        rule("shell", "hostname -s"),
        rule("shell", "uptime"),
        rule("shell", "python3 manage.py"),
        rule("shell", "sudo apt"),
        rule("shell", "bash -c"),
        rule("shell", "rm -rf"),
        rule("shell", "ls |"),
        rule("shell", "git push"),
        rule("systemd", "systemctl --user restart"),
        rule("write_file", "write /tmp/x"),
    ];
    let stay = s.migrate_once(dir.path(), &rules).unwrap().expect("it ran");
    assert_eq!(stay, vec![rule("systemd", "systemctl --user restart"), rule("write_file", "write /tmp/x")], "other tools' rules stay, every shell rule leaves");
    let file = s.snapshot();
    let m = file.migration.clone().unwrap();
    let carried: Vec<&str> = m.carried.iter().map(|c| c.prefix.as_str()).collect();
    assert!(carried.contains(&"hostname -s") && carried.contains(&"uptime"), "{carried:?}");
    // Exactly those words: every word a literal, nothing after them.
    let host = file.entries.iter().find(|e| e.program.ends_with("hostname")).unwrap();
    assert_eq!((host.args.clone(), host.rest.clone(), host.source), (vec![lit("-s")], None, Source::Migrated));
    assert!(s.check("hostname -s")["entry"].is_string());
    assert!(s.check("hostname -s -f")["entry"].is_null(), "never 'anything after these two words'");
    let up = file.entries.iter().find(|e| e.program.ends_with("uptime")).unwrap();
    assert!(up.args.is_empty() && up.rest.is_none(), "a one-word rule: the program alone");
    let not: Vec<(&str, &str)> = m.not_carried.iter().map(|n| (n.prefix.as_str(), n.reason.as_str())).collect();
    for (prefix, class) in [("python3 manage.py", "class C"), ("sudo apt", "class A"), ("bash -c", "class B"), ("rm -rf", "class F"), ("ls |", "class H")] {
        assert!(not.iter().any(|(p, r)| *p == prefix && r.contains(class)), "{prefix} not carried over with {class}: {not:?}");
    }
    // `git push` is carried over only where git is installed, and then as exactly `git push`.
    if let Some(git) = file.entries.iter().find(|e| e.program.ends_with("/git")) {
        assert_eq!(git.args, vec![lit("push")]);
        assert!(s.check("git push --force-with-lease origin main")["entry"].is_null());
    }
    // The engine has them at once.
    assert_eq!(engine.allow_list().entries().len(), file.entries.len());
    // The old value, as it was.
    let backup: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.path().join(BACKUP)).unwrap()).unwrap();
    assert_eq!(backup["rules"].as_array().unwrap().len(), rules.len());
    // The view lists what was not carried over.
    assert_eq!(s.view()["notCarried"].as_array().unwrap().len(), m.not_carried.len());
}

#[test]
fn it_runs_once_and_keeps_the_first_backup() {
    let dir = tempfile::tempdir().unwrap();
    let s = AllowStore::open(dir.path());
    let first = vec![rule("shell", "hostname -s")];
    assert!(s.migrate_once(dir.path(), &first).unwrap().is_some());
    let backup = std::fs::read(dir.path().join(BACKUP)).unwrap();
    let entries = s.snapshot().entries;
    // A second start, from the file: nothing to do, nothing added, the backup unchanged.
    let again = AllowStore::open(dir.path());
    assert_eq!(again.migrate_once(dir.path(), &[rule("shell", "uptime")]).unwrap(), None);
    assert_eq!(again.snapshot().entries, entries);
    assert_eq!(std::fs::read(dir.path().join(BACKUP)).unwrap(), backup);
}

#[test]
fn a_rule_already_in_the_list_is_not_added_twice_and_no_rules_is_fine() {
    let dir = tempfile::tempdir().unwrap();
    let s = AllowStore::open(dir.path());
    s.add(&EntryInput { program: "hostname".into(), args: vec![lit("-s")], rest: None, note: String::new() }).unwrap();
    s.migrate_once(dir.path(), &[rule("shell", "hostname -s")]).unwrap();
    assert_eq!(s.snapshot().entries.len(), 1);
    assert_eq!(s.snapshot().migration.unwrap().carried.len(), 1, "counted as carried, to the entry that was there");
    let empty = tempfile::tempdir().unwrap();
    let e = AllowStore::open(empty.path());
    assert_eq!(e.migrate_once(empty.path(), &[]).unwrap(), Some(vec![]));
    assert!(e.snapshot().migration.is_some(), "marked as done");
}
