//! The probe of a child's file call and the report line (agents.md section 2b): temporary folders only.

use super::*;
use serde_json::json;

struct Dir {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

fn dir() -> Dir {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    std::fs::write(root.join("notes.txt"), "the owner's notes\n").unwrap();
    std::fs::write(root.join("logo.png"), [0x89u8, b'P', b'N', b'G', 0xff, 0xfe]).unwrap();
    Dir { _tmp: tmp, root }
}

fn never(_: &Path) -> bool {
    false
}

fn at(d: &Dir, name: &str) -> String {
    d.root.join(name).display().to_string()
}

#[test]
fn a_whole_write_over_a_file_that_is_there_replaces_it() {
    let d = dir();
    let text = probe("write_file", &json!({"path": at(&d, "notes.txt"), "content": "x"}), None, &d.root, never).unwrap();
    assert_eq!(text, Probe { path: d.root.join("notes.txt"), replaces: true, undo: true }, "text: the journal keeps it");
    let binary = probe("write", &json!({"file_path": at(&d, "logo.png"), "content": "x", "mode": "overwrite"}), None, &d.root, never).unwrap();
    assert_eq!(binary, Probe { path: d.root.join("logo.png"), replaces: true, undo: false }, "binary: no copy can be kept");
}

#[test]
fn an_edit_an_append_a_create_a_new_file_and_its_own_file_replace_nothing() {
    let d = dir();
    let png = at(&d, "logo.png");
    for (tool, input) in [
        ("edit_file", json!({"path": png, "old": "P", "new": "Q"})),
        ("write_file", json!({"path": png, "content": "x", "mode": "append"})),
        ("write_file", json!({"path": png, "content": "x", "mode": "create"})),
        ("write_file", json!({"path": at(&d, "new.bin"), "content": "x"})),
    ] {
        let p = probe(tool, &input, None, &d.root, never).unwrap();
        assert!(!p.replaces && p.undo, "{tool} {input}");
    }
    let own = probe("write_file", &json!({"path": png, "content": "x"}), None, &d.root, |p| p == d.root.join("logo.png")).unwrap();
    assert!(!own.replaces, "a file this child wrote");
    assert!(probe("read_file", &json!({"path": png}), None, &d.root, never).is_none(), "not a file write");
    assert!(probe("shell", &json!({"command": format!("cp /dev/null {png}")}), None, &d.root, never).is_none());
}

#[test]
fn the_path_is_the_resolved_one_relative_home_dotdot_and_links() {
    let d = dir();
    std::fs::create_dir_all(d.root.join("wt/src")).unwrap();
    std::os::unix::fs::symlink(d.root.join("logo.png"), d.root.join("wt/src/icon.png")).unwrap();
    let rel = probe("write_file", &json!({"path": "src/icon.png", "content": "x"}), Some(&d.root.join("wt")), &d.root, never).unwrap();
    assert_eq!((rel.path.clone(), rel.replaces, rel.undo), (d.root.join("logo.png"), true, false), "a worker's relative path through a link");
    let home = probe("write_file", &json!({"path": "~/notes.txt", "content": "x"}), None, &d.root, never).unwrap();
    assert_eq!(home.path, d.root.join("notes.txt"));
    let dots = probe("write_file", &json!({"path": format!("{}/wt/../logo.png", d.root.display()), "content": "x"}), None, &d.root, never).unwrap();
    assert_eq!((dots.path, dots.undo), (d.root.join("logo.png"), false));
}

#[test]
fn only_a_replacement_no_copy_can_be_kept_of_is_destructive() {
    let a = CallAssessment::from_contract(&crate::tool::ToolContract::read_only("write_file", "w", json!({})).mutating(crate::tool::SideEffect::Workspace, crate::tool::Risk::Medium), "write /x".into(), "write /x".into());
    let kept = Probe { path: "/x".into(), replaces: true, undo: true };
    assert!(!assess(&kept, a.clone()).destructive);
    let lost = assess(&Probe { path: "/x".into(), replaces: true, undo: false }, a.clone());
    assert!(lost.destructive && lost.summary.ends_with("replaces /x, a file this subagent did not write, and its old content cannot be kept for an undo"), "{}", lost.summary);
    assert!(!assess(&Probe { path: "/x".into(), replaces: false, undo: false }, a).destructive, "a new file");
}

#[test]
fn the_record_keeps_what_the_child_wrote_and_the_report_lists_what_it_replaced() {
    let d = dir();
    let records = Records::default();
    assert_eq!(records.line("c1"), None);
    let new = d.root.join("made.txt");
    records.done("c1", &Probe { path: new.clone(), replaces: false, undo: true });
    assert!(records.written("c1", &new) && !records.written("c2", &new), "per child");
    records.done("c1", &Probe { path: d.root.join("notes.txt"), replaces: true, undo: true });
    assert_eq!(records.line("c1").unwrap(), format!("Replaced 1 existing file this subagent did not write: {} (each can be undone in the change journal).", d.root.join("notes.txt").display()));
    records.done("c1", &Probe { path: d.root.join("logo.png"), replaces: true, undo: false });
    let line = records.line("c1").unwrap();
    assert!(line.starts_with("Replaced 2 existing files") && line.contains("logo.png (no copy kept)") && line.contains("except where no copy was kept"), "{line}");
    for i in 0..12 {
        records.done("c3", &Probe { path: format!("/f{i}").into(), replaces: true, undo: true });
    }
    assert!(records.line("c3").unwrap().contains(", and 2 more ("), "{}", records.line("c3").unwrap());
}
