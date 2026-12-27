//! A run that is in an evaluation set is never deleted and its record folder never trimmed (workflows.md section 32.2). Nothing deletes a run
//! today; this walk of the sources fails when a file that knows the folder of the runs starts removing things without asking `deletable`.

use std::path::{Path, PathBuf};

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            // Their own `run_dir`s are of training and of model migration, not of workflow runs.
            if !["tests", "training", "local_models"].contains(&name.as_str()) {
                sources(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") && !name.starts_with("test") {
            out.push(path);
        }
    }
}

/// The source without its `#[cfg(test)] mod` at the end.
fn product(text: &str) -> &str {
    text.split("#[cfg(test)]\nmod tests {").next().unwrap_or(text)
}

#[test]
fn nothing_in_the_daemon_deletes_a_run_folder() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for krate in ["kagent-core/src", "kagentd/src"] {
        sources(&root.join(krate), &mut files);
    }
    let (mut knows, mut bad) = (0, Vec::new());
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let code = product(&text);
        if !["run_dir", "RunStore", "join(\"runs\")"].iter().any(|k| code.contains(k)) {
            continue;
        }
        knows += 1;
        if ["remove_dir_all", "remove_dir(", "remove_file("].iter().any(|k| code.contains(k)) && !code.contains("deletable(") {
            bad.push(file.display().to_string());
        }
    }
    assert!(knows >= 4, "the walk found only {knows} files that know the folder of the runs: it looks in the wrong place");
    assert!(bad.is_empty(), "these files know the runs' folder and remove things without asking Engine::deletable: {bad:#?}");
}
