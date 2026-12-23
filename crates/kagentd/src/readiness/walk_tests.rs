//! The source walk of the readiness guard (pr-readiness.md section 10): only the guard names the `gh` program for readiness, no other
//! readiness source starts a process, and the words of the token commands, of `gh`'s debug log, of the GraphQL call and of the merge
//! mutation appear in no other non-test source of the workspace.

use std::path::{Path, PathBuf};

/// A copy of `kagent_core::gitsafe`'s rule (it is `pub(crate)` there).
fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    rel.contains("/tests/") || name.starts_with("tests") || name.ends_with("tests.rs") || name.ends_with("_test.rs")
}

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

const GUARD: &str = "crates/kagentd/src/readiness/gh.rs";
const NAMES_GH: [&str; 5] = [
    "crates/kagentd/src/tracker/evidence/gh.rs",
    "crates/kagentd/src/tracker/evidence/mod.rs",
    "crates/kagentd/src/tracker/evidence/settings.rs",
    "crates/kagentd/src/tracker/evidence/run.rs",
    GUARD,
];
/// Words no source but the guard may hold: the token commands, the debug log, the GraphQL call, the merge mutation.
const WORDS: [&str; 7] = ["--show-token", "\"auth\", \"token\"", "\"token\", \"auth\"", "GH_DEBUG", "api graphql", "\"graphql\"", "mergePullRequest"];
/// Ways a readiness source would start a process of its own.
const SPAWNS: [&str; 6] = ["Command::new", "tokio_command", "process::Command", "std::process", "tokio::process", ".spawn()"];

/// What breaks the rules in `files` (relative path, text).
fn findings(files: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (rel, text) in files {
        if is_test_file(rel) {
            continue;
        }
        if text.contains("\"gh\"") && !NAMES_GH.contains(&rel.as_str()) {
            out.push(format!("{rel} names the gh program"));
        }
        if text.contains("run(\"gh\"") && rel != NAMES_GH[0] {
            out.push(format!("{rel} runs gh"));
        }
        for w in WORDS {
            if text.contains(w) && !(rel == GUARD && w == "\"graphql\"") {
                out.push(format!("{rel} holds {w}"));
            }
        }
        if rel.starts_with("crates/kagentd/src/readiness/") && rel != GUARD {
            for s in SPAWNS {
                if text.contains(s) {
                    out.push(format!("{rel} starts a process ({s})"));
                }
            }
        }
    }
    out
}

#[test]
fn no_other_source_runs_gh_with_its_own_arguments() {
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    let mut paths = Vec::new();
    walk(&root.join("crates"), &mut paths);
    assert!(paths.len() > 200, "the walk found the sources");
    let files: Vec<(String, String)> =
        paths.iter().map(|p| (p.strip_prefix(&root).unwrap().to_string_lossy().to_string(), std::fs::read_to_string(p).unwrap_or_default())).collect();
    let named: Vec<&str> = files.iter().filter(|(r, t)| !is_test_file(r) && t.contains("\"gh\"")).map(|(r, _)| r.as_str()).collect();
    let mut named = named;
    named.sort();
    let mut want = NAMES_GH.to_vec();
    want.sort();
    assert_eq!(named, want, "the files that name the gh program");
    let bad = findings(&files);
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn the_walk_finds_a_planted_call() {
    let f = |rel: &str, text: &str| vec![(rel.to_string(), text.to_string())];
    assert!(!findings(&f("crates/kagentd/src/runs/x.rs", "let p = \"gh\";")).is_empty(), "another file naming gh");
    assert!(!findings(&f("crates/kagentd/src/tracker/evidence/run.rs", "sys.run(\"gh\", &[\"pr\"])")).is_empty(), "another runner of gh");
    assert!(!findings(&f("crates/kagent-core/src/x.rs", "[\"auth\", \"token\"]")).is_empty(), "the token command");
    assert!(!findings(&f("crates/kagentd/src/x.rs", "env(\"GH_DEBUG\", \"api\")")).is_empty(), "the debug log");
    assert!(!findings(&f("crates/kagentd/src/x.rs", "\"mutation{mergePullRequest}\"")).is_empty(), "the merge mutation");
    assert!(!findings(&f("crates/kagentd/src/x.rs", "[\"api\", \"graphql\"]")).is_empty(), "the GraphQL call");
    assert!(!findings(&f("crates/kagentd/src/readiness/poll.rs", "tokio::process::Command::new(p)")).is_empty(), "a spawn in readiness");
    assert!(findings(&f("crates/kagentd/src/readiness/gh_tests.rs", "\"gh\" GH_DEBUG Command::new")).is_empty(), "test files are not walked");
    assert!(findings(&f(GUARD, "\"gh\" Command::new \"graphql\"")).is_empty(), "the guard itself may");
}
