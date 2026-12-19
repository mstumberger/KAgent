//! A test that makes a fake program goes through `kagent_core::testkit::write_program`: a source scan
//! (the same style as the `gitsafe::STARTERS` guard) fails on a test file that gives a file an exec mode itself.
//! Why: a test that writes a script and runs it at once gets "Text file busy" at times (see testkit.rs).
//!
//! What counts: in test code (a whole file under `tests/` or named `tests*.rs` / `*_tests.rs` / `*_test.rs`,
//! else everything after the first `#[cfg(test)]`) a line that sets a mode with an exec bit for the owner
//! (`0o7xx`, `0o5xx`, `0o3xx`, `0o1xx` next to `set_permissions`, `from_mode(`, `set_mode(` or `.mode(0o`),
//! or starts `chmod`. A line that sets the mode of a folder, not of a program, ends with `// not a program`.

use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && !p.ends_with("target") && !p.ends_with("node_modules") {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    rel.contains("/tests/") || name.starts_with("tests") || name.ends_with("tests.rs") || name.ends_with("_test.rs")
}

/// Does the line write a mode literal whose owner digit has the exec bit?
fn exec_mode_literal(line: &str) -> bool {
    let mut rest = line;
    while let Some(i) = rest.find("0o") {
        let digits: String = rest[i + 2..].chars().take_while(|c| ('0'..='7').contains(c)).collect();
        if digits.len() == 3 && matches!(digits.as_bytes()[0], b'1' | b'3' | b'5' | b'7') {
            return true;
        }
        rest = &rest[i + 2..];
    }
    false
}

/// The offending lines of one source file (`rel` is its path from the repository root), as `rel:line`.
fn offences(rel: &str, text: &str) -> Vec<String> {
    let mut in_test = is_test_file(rel);
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim() == "#[cfg(test)]" {
            in_test = true;
        }
        if !in_test || line.contains("// not a program") || line.trim_start().starts_with("//") {
            continue;
        }
        let sets = ["set_permissions(", "from_mode(", "set_mode(", ".mode(0o"].iter().any(|s| line.contains(s));
        if (sets && exec_mode_literal(line)) || line.contains("Command::new(\"chmod\")") {
            out.push(format!("{rel}:{}", n + 1));
        }
    }
    out
}

#[test]
fn the_scan_sees_the_old_way_and_not_the_new() {
    let old = "#[cfg(test)]\nmod t {\n    std::fs::write(&p, b).unwrap();\n    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();\n}\n";
    assert_eq!(offences("crates/x/src/a.rs", old), ["crates/x/src/a.rs:4"]);
    assert_eq!(offences("crates/x/tests/a.rs", "Command::new(\"chmod\").args([\"+x\"]);\n"), ["crates/x/tests/a.rs:1"]);
    assert!(offences("crates/x/src/a.rs", "set_permissions(d, from_mode(0o755));\n#[cfg(test)]\nmod t {}\n").is_empty(), "product code is not touched");
    assert!(offences("crates/x/src/a.rs", "#[cfg(test)]\nset_permissions(d, from_mode(0o700)); // not a program\nset_permissions(f, from_mode(0o600));\n").is_empty());
    assert!(offences("crates/x/src/a.rs", "#[cfg(test)]\nkagent_core::testkit::write_program(&p, b);\n").is_empty());
}

#[test]
fn a_fake_program_in_a_test_is_written_by_write_program() {
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    let mut files = Vec::new();
    walk(&root.join("crates"), &mut files);
    walk(&root.join("window"), &mut files);
    assert!(files.len() > 200, "the sources were found");
    let mut found = Vec::new();
    for p in &files {
        let rel = p.strip_prefix(&root).unwrap().to_string_lossy().to_string();
        if rel == "crates/kagent-core/src/testkit.rs" || rel == "crates/kagent-core/tests/testprog_guard.rs" {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(p) {
            found.extend(offences(&rel, &text));
        }
    }
    assert!(found.is_empty(), "a test makes a program executable itself (\"Text file busy\" at times): use kagent_core::testkit::write_program (testkit.rs). At: {found:#?}");
}
