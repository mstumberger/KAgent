//! The open flags come from ONE definition (`crates/kagent-core/src/platform/open_flags.rs`, which takes them from `libc`): their
//! numbers differ by architecture (aarch64's `O_NOFOLLOW` is 0o100000, x86_64's 0o400000), so a number written by hand is right on
//! one machine and silently follows links on another. This scan fails on a `const O_...: i32 =` line or an octal literal in a
//! `custom_flags(` call anywhere else, with file:line.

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

fn has_octal(s: &str) -> bool {
    s.match_indices("0o").any(|(i, _)| s[i + 2..].chars().next().is_some_and(|c| ('0'..='7').contains(&c)))
}

/// The offending lines of one source file as `rel:line`.
fn offences(rel: &str, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let t = line.trim_start();
        if t.starts_with("//") {
            continue;
        }
        let const_flag = t.strip_prefix("pub ").unwrap_or(t).strip_prefix("const O_").is_some() && t.contains(": i32") && t.contains('=');
        let octal_call = line.find("custom_flags(").is_some_and(|i| has_octal(line[i..].split(')').next().unwrap_or("")));
        if const_flag || octal_call {
            out.push(format!("{rel}:{}", n + 1));
        }
    }
    out
}

#[test]
fn the_scan_sees_a_hand_written_flag() {
    assert_eq!(offences("a.rs", "x\nconst O_NOFOLLOW: i32 = 0o400000;\n"), ["a.rs:2"]);
    assert_eq!(offences("a.rs", "pub const O_NONBLOCK: i32 = 2048;\n"), ["a.rs:1"]);
    assert_eq!(offences("a.rs", "o.custom_flags(0o400000 | 1)\n"), ["a.rs:1"]);
    assert!(offences("a.rs", "o.write(true).custom_flags(O_NOFOLLOW | O_NONBLOCK).mode(0o644);\n").is_empty(), "a mode is not a flag");
    assert!(offences("a.rs", "o.custom_flags(O_NOFOLLOW | O_NONBLOCK)\n// const O_X: i32 = 0o1;\nconst MODE: u32 = 0o644;\n").is_empty());
}

#[test]
fn no_open_flag_is_written_by_hand() {
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    let mut files = Vec::new();
    walk(&root.join("crates"), &mut files);
    walk(&root.join("window"), &mut files);
    assert!(files.len() > 200, "the sources were found");
    let mut found = Vec::new();
    for p in &files {
        let rel = p.strip_prefix(&root).unwrap().to_string_lossy().to_string();
        if rel == "crates/kagent-core/tests/open_flags_guard.rs" || rel == "crates/kagent-core/src/platform/open_flags.rs" {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(p) {
            found.extend(offences(&rel, &text));
        }
    }
    assert!(found.is_empty(), "an open flag is written by hand (its number differs by architecture): use kagent_core::platform::open_flags (libc). At: {found:#?}");
}
