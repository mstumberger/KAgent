//! The finder judged on the HANDLE it opened (a folder swapped for a link after the checks, a hard link) and the cap on notes
//! (import.md section 10.1). Fixtures are temporary folders; `CANARY-imp-5b2c` must never be read.

use std::os::unix::fs::symlink;
use std::time::{Duration, Instant};

use super::instructions::scan;
use super::instructions_hook;

const CANARY: &str = "CANARY-imp-5b2c";

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

fn put(path: &std::path::Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_parent_folder_swapped_for_a_link_after_the_checks_is_refused_on_the_opened_handle() {
    let (home, proj, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    put(&proj.path().join(".github/copilot-instructions.md"), "the real file");
    put(&out.path().join("gh/copilot-instructions.md"), CANARY);
    let (p, o) = (proj.path().to_path_buf(), out.path().join("gh"));
    // Between the checks on the path (which pass) and the open, `.github` becomes a link to a folder outside.
    instructions_hook::set(move |path| {
        if path.ends_with("copilot-instructions.md") && !p.join(".github").is_symlink() {
            std::fs::remove_dir_all(p.join(".github")).unwrap();
            symlink(&o, p.join(".github")).unwrap();
        }
    });
    let s = scan(home.path(), &[proj.path().to_path_buf()], &[], None, soon());
    instructions_hook::clear();
    assert!(proj.path().join(".github").is_symlink(), "the swap happened");
    assert!(s.found.is_empty(), "{:?}", s.found);
    assert!(s.notes.iter().any(|n| n.reason == "outside the folder"), "{:?}", s.notes);
    assert!(!format!("{:?} {:?}", s.found, s.notes).contains(CANARY));
}

#[test]
fn a_file_with_a_second_name_is_refused() {
    let (home, proj, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    put(&out.path().join("outside.md"), CANARY);
    std::fs::hard_link(out.path().join("outside.md"), proj.path().join("CLAUDE.md")).unwrap();
    put(&proj.path().join("AGENTS.md"), "a file with one name");
    let s = scan(home.path(), &[proj.path().to_path_buf()], &[], None, soon());
    assert_eq!(s.found.len(), 1, "{:?}", s.notes);
    assert!(s.notes.iter().any(|n| n.path.ends_with("CLAUDE.md") && n.reason == "has more than one hard link"), "{:?}", s.notes);
    assert!(!format!("{:?} {:?}", s.found, s.notes).contains(CANARY));
}

#[test]
fn notes_are_capped_with_one_line_for_the_rest() {
    let (home, proj, out) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    put(&out.path().join("t.md"), CANARY);
    for i in 0..150 {
        std::fs::create_dir_all(proj.path().join(".claude/rules")).unwrap();
        symlink(out.path().join("t.md"), proj.path().join(format!(".claude/rules/l{i:03}.md"))).unwrap();
    }
    let s = scan(home.path(), &[proj.path().to_path_buf()], &[], None, soon());
    assert_eq!(s.notes.len(), 101, "{}", s.notes.len());
    assert!(s.notes[100].reason.starts_with("50 more notes not listed"), "{:?}", s.notes[100]);
    assert!(s.found.is_empty());
}

#[test]
fn a_secret_in_an_address_is_masked_and_a_masked_named_secret_is_stored_masked() {
    let (home, proj) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    put(&proj.path().join("CLAUDE.md"), "Database: postgres://dev:S3cretPass99@db.example/x\nand https://user:pw0rd1234@host/p\n");
    put(&proj.path().join("AGENTS.md"), "token: abcdefgh123\nOther line.\n");
    let s = scan(home.path(), &[proj.path().to_path_buf()], &[], None, soon());
    assert_eq!(s.found.len(), 2, "{:?}", s.notes);
    for f in &s.found {
        let p = f.prepared.as_ref().unwrap_or_else(|| panic!("a masked secret does not refuse the file: {:?}", f.refusal));
        let shown = format!("{:?} {}", p.preview, p.body);
        assert!(shown.contains("<redacted"), "{shown}");
        for leaked in ["S3cretPass99", "pw0rd1234", "abcdefgh123"] {
            assert!(!shown.contains(leaked), "{leaked} in {shown}");
        }
    }
    let by = |tail: &str| s.found.iter().find(|f| f.path.ends_with(tail)).unwrap().prepared.as_ref().unwrap().secrets;
    assert_eq!((by("CLAUDE.md"), by("AGENTS.md")), (2, 1));
}
