//! A run that is in an evaluation set is never deleted and its record folder never trimmed (workflows.md section 32.2). Nothing deletes a run
//! today. Every place in the code of the workflows and of the runs that removes something is listed here with its count, each one read and
//! found not to touch a run's folder. A new removal fails this test: read it, and when it can reach a run's folder make it ask
//! `Engine::deletable` first.

use std::path::{Path, PathBuf};

const REMOVALS: [(&str, usize); 8] = [
    // The temporary file of a saved approval.
    ("kagent-core/src/workflow/checks/approvals.rs", 1),
    // The scratch folder of a check's sandbox.
    ("kagent-core/src/workflow/checks/sandboxed.rs", 2),
    // The record of a comparison (its candidates' runs stay).
    ("kagent-core/src/workflow/compare/store.rs", 1),
    // A deleted evaluation set's own folder and the temporary file of a revision.
    ("kagent-core/src/workflow/evalset/mod.rs", 2),
    // The scorecard's file, on the owner's Reset.
    ("kagent-core/src/workflow/scorecard/store.rs", 1),
    // A workflow definition's file, on the owner's Delete.
    ("kagentd/src/runs/defs.rs", 1),
    // A flow definition's file, on the owner's Delete.
    ("kagentd/src/runs/flows.rs", 1),
    // The layout file of a deleted workflow's canvas (`<config>/flows/layouts/`), never under a run's folder.
    ("kagentd/src/runs/layout.rs", 1),
];

const CALLS: [&str; 3] = ["remove_dir_all", "remove_dir(", "remove_file("];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for path in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten().map(|e| e.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        if path.is_dir() {
            if name != "tests" {
                sources(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") && !name.starts_with("test") {
            out.push(path);
        }
    }
}

#[test]
fn every_removal_in_the_workflows_and_the_runs_is_one_that_was_read() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for dir in ["kagent-core/src/workflow", "kagentd/src/runs"] {
        sources(&root.join(dir), &mut files);
    }
    let mut found: Vec<(String, usize)> = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        // Without the `#[cfg(test)] mod` at the end.
        let code = text.split("#[cfg(test)]\nmod tests {").next().unwrap_or(&text);
        let count: usize = CALLS.iter().map(|c| code.matches(c).count()).sum();
        if count > 0 {
            found.push((file.strip_prefix(root).unwrap().to_string_lossy().to_string(), count));
        }
    }
    found.sort();
    let listed: Vec<(String, usize)> = REMOVALS.iter().map(|(f, n)| (f.to_string(), *n)).collect();
    assert_eq!(found, listed, "a removal in the code of the workflows or the runs was added, moved or taken out");
}
