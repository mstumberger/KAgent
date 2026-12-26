//! After the training (training.md section 11): the adapter and the GGUF are kept under `models.dir/kagent/trained/<name>-v<N>/` with a file that says
//! where they came from; the model library lists such a file as "trained here".

use std::path::{Path, PathBuf};

use chrono::Utc;
use kagent_core::models_folder::ModelsRoot;
use serde_json::{json, Value};

use super::types::{RunConfig, State};

const FILE: &str = "trained.json";

pub fn label(config: &RunConfig, state: &State) -> String {
    format!("{}-v{}", config.name, state.version)
}

/// `<models>/kagent/trained/<label>` (nothing is made).
pub fn model_dir(root: &ModelsRoot, label: &str) -> PathBuf {
    root.path().join("kagent").join("trained").join(label)
}

/// `path` from the trainer (a third-party program's JSON) only when it lies in the run's own folder: its real path under the real
/// `run_dir`, reached through no link (fix round S6). The trainer's words are data: never a path elsewhere.
fn in_run(run_dir: &Path, path: &Path) -> Result<PathBuf, String> {
    let base = std::fs::canonicalize(run_dir).map_err(|e| format!("the run's folder {} cannot be read ({e})", run_dir.display()))?;
    let m = std::fs::symlink_metadata(path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
    if m.file_type().is_symlink() {
        return Err(format!("{} is a link: the trainer's output must be files of its own run", path.display()));
    }
    let real = std::fs::canonicalize(path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
    if !real.starts_with(&base) || real == base {
        return Err(format!("{} is not inside the run's folder {}: nothing is moved from elsewhere", path.display(), base.display()));
    }
    Ok(real)
}

/// A file or a folder of the run moved INTO the models folder: every file lands where the guard allows (`destination`: only below
/// `kagent/`, folders made below the root only, never through a link); a rename, else (another file system) a copy to a temp name,
/// synced, linked to its name without replacing anything, and the source removed. A link anywhere in it stops the move.
fn mv(root: &ModelsRoot, from: &Path, to: &Path) -> Result<(), String> {
    let m = std::fs::symlink_metadata(from).map_err(|e| e.to_string())?;
    if m.file_type().is_symlink() {
        return Err(format!("{} is a link: it is not moved", from.display()));
    }
    if m.is_dir() {
        for e in std::fs::read_dir(from).map_err(|e| e.to_string())? {
            let e = e.map_err(|e| e.to_string())?;
            mv(root, &e.path(), &to.join(e.file_name()))?;
        }
        return std::fs::remove_dir(from).map_err(|e| e.to_string());
    }
    if !m.is_file() {
        return Err(format!("{} is not a regular file: it is not moved", from.display()));
    }
    let to = root.destination(to).map_err(|r| r.to_string())?;
    if std::fs::symlink_metadata(&to).is_ok() {
        return Err(format!("{} is there already: nothing is replaced", to.display()));
    }
    if std::fs::rename(from, &to).is_ok() {
        return Ok(());
    }
    copy_then_link(from, &to)?;
    std::fs::remove_file(from).map_err(|e| e.to_string())
}

/// Across file systems: `<to>.part` made new (0600), filled, synced, then linked to `to` (fails when `to` appeared) and removed.
fn copy_then_link(from: &Path, to: &Path) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut part = to.as_os_str().to_os_string();
    part.push(".part");
    let part = PathBuf::from(part);
    let mut src = std::fs::File::open(from).map_err(|e| e.to_string())?;
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(kagent_core::platform::open_flags::O_NOFOLLOW).open(&part).map_err(|e| format!("{} could not be made ({e})", part.display()))?;
    let copied = std::io::copy(&mut src, &mut out).and_then(|_| out.flush()).and_then(|()| out.sync_all());
    drop(out);
    let linked = copied.and_then(|()| std::fs::hard_link(&part, to));
    let _ = std::fs::remove_file(&part);
    linked.map_err(|e| format!("{} could not be written ({e})", to.display()))?;
    if let Some(dir) = to.parent() {
        let _ = std::fs::File::open(dir).and_then(|d| d.sync_all());
    }
    Ok(())
}

/// Move the adapter and the GGUF of the run in `run_dir` to their folder in the models folder and write the provenance. The GGUF's
/// new path. Both paths must be the run's own files (`in_run`).
pub fn place(root: &ModelsRoot, config: &RunConfig, state: &State, run_dir: &Path, gguf: &Path, adapter: Option<&Path>) -> Result<PathBuf, String> {
    let gguf = in_run(run_dir, gguf)?;
    let adapter = adapter.filter(|a| std::fs::symlink_metadata(a).is_ok()).map(|a| in_run(run_dir, a)).transpose()?;
    let name = label(config, state);
    let dir = root.own(&Path::new("trained").join(&name)).map_err(|e| format!("{} could not be made: {e}", model_dir(root, &name).display()))?;
    let target = dir.join(format!("{name}.gguf"));
    mv(root, &gguf, &target).map_err(|e| format!("the GGUF could not be moved: {e}"))?;
    if let Some(a) = adapter {
        let old = root.own(&Path::new("trained").join(&name).join("adapter")).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(old);
        mv(root, &a, &dir.join("adapter")).map_err(|e| format!("the adapter could not be moved: {e}"))?;
    }
    let c = &state.counts;
    let provenance = json!({
        "name": config.name, "version": state.version, "label": name, "teacher": config.teacher, "student": config.student, "run": state.id,
        "samples": {"accepted": c.accepted, "train": c.train_accepted, "heldout": c.heldout_accepted, "rejected": c.rejected, "skipped": c.skipped},
        "scores": null, "offered": false, "trainedAt": Utc::now(),
    });
    let file = root.destination(&dir.join(FILE)).map_err(|e| e.to_string())?;
    super::store::write_atomic(&file, &serde_json::to_string_pretty(&provenance).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(target)
}

/// What a trained model's folder says about it; none for any other file.
pub fn provenance_of(gguf: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(gguf.parent()?.join(FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Add the scores and the offer to the provenance file next to `gguf` (written where the models folder's guard allows).
pub fn record_scores(root: &ModelsRoot, gguf: &Path, scores: Value, offered: bool) -> Result<(), String> {
    let Some(dir) = gguf.parent() else { return Ok(()) };
    let Some(mut p) = provenance_of(gguf) else { return Ok(()) };
    p["scores"] = scores;
    p["offered"] = json!(offered);
    let file = root.destination(&dir.join(FILE)).map_err(|e| e.to_string())?;
    super::store::write_atomic(&file, &serde_json::to_string_pretty(&p).unwrap_or_default()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::types::tests::test_config;
    use super::*;

    fn state() -> State {
        let d = tempfile::tempdir().unwrap();
        super::super::store::Store::new(d.path()).create(&test_config()).unwrap()
    }

    #[test]
    fn the_model_is_kept_in_its_folder_with_where_it_came_from_and_the_library_can_read_it() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("out");
        std::fs::create_dir_all(out.join("adapter")).unwrap();
        std::fs::write(out.join("adapter/adapter_config.json"), "{}").unwrap();
        std::fs::write(out.join("m.gguf"), b"GGUF").unwrap();
        let (config, mut st) = (test_config(), state());
        st.counts.accepted = 70;
        st.counts.train_accepted = 60;
        let models = d.path().join("models");
        let root = crate::local_models::root::test_root(&models);
        let gguf = place(&root, &config, &st, d.path(), &out.join("m.gguf"), Some(&out.join("adapter"))).unwrap();
        assert_eq!(gguf, models.join("kagent/trained/rust-coder-9b-v1/rust-coder-9b-v1.gguf"));
        assert!(gguf.is_file() && gguf.parent().unwrap().join("adapter/adapter_config.json").is_file());
        assert!(!out.join("m.gguf").exists(), "moved, not copied");
        let p = provenance_of(&gguf).unwrap();
        assert_eq!((p["teacher"].as_str(), p["student"].as_str(), p["samples"]["train"].as_u64()), (Some("p::big"), Some("qwen2.5-coder-7b"), Some(60)));
        assert!(p["scores"].is_null() && p["offered"] == false);
        record_scores(&root, &gguf, json!({"base": 0.4, "trained": 0.6}), true).unwrap();
        let p = provenance_of(&gguf).unwrap();
        assert_eq!((p["scores"]["trained"].as_f64(), p["offered"].as_bool()), (Some(0.6), Some(true)));
        assert!(provenance_of(&d.path().join("elsewhere.gguf")).is_none(), "another file is not a trained model");
    }

    #[test]
    fn only_the_runs_own_files_are_placed_and_a_link_in_them_stops_the_move() {
        let d = tempfile::tempdir().unwrap();
        let run = d.path().join("run");
        let out = run.join("out");
        std::fs::create_dir_all(out.join("adapter")).unwrap();
        let (config, st) = (test_config(), state());
        let models = d.path().join("models");
        let root = crate::local_models::root::test_root(&models);
        // The trainer names a file outside its run: refused, and the file stays where it is.
        let theirs = d.path().join("theirs.gguf");
        std::fs::write(&theirs, b"GGUF theirs").unwrap();
        let e = place(&root, &config, &st, &run, &theirs, None).unwrap_err();
        assert!(e.contains("not inside the run's folder"), "{e}");
        assert!(theirs.exists());
        // A link in the run that points out of it: refused too.
        std::os::unix::fs::symlink(&theirs, out.join("m.gguf")).unwrap();
        assert!(place(&root, &config, &st, &run, &out.join("m.gguf"), None).unwrap_err().contains("is a link"));
        std::fs::remove_file(out.join("m.gguf")).unwrap();
        // A link inside the adapter folder stops the move of the adapter: nothing of the outside file is taken.
        std::fs::write(out.join("m.gguf"), b"GGUF").unwrap();
        std::os::unix::fs::symlink(&theirs, out.join("adapter/weights.bin")).unwrap();
        let e = place(&root, &config, &st, &run, &out.join("m.gguf"), Some(&out.join("adapter"))).unwrap_err();
        assert!(e.contains("the adapter could not be moved") && e.contains("is a link"), "{e}");
        assert!(!models.join("kagent/trained/rust-coder-9b-v1/adapter/weights.bin").exists() && theirs.exists());
    }

    #[test]
    fn the_copy_goes_through_a_temp_and_never_replaces_a_file() {
        let d = tempfile::tempdir().unwrap();
        let (from, to) = (d.path().join("a.gguf"), d.path().join("b.gguf"));
        std::fs::write(&from, b"GGUF copy").unwrap();
        copy_then_link(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"GGUF copy");
        assert!(!d.path().join("b.gguf.part").exists(), "the temp is gone");
        std::fs::write(&from, b"GGUF other").unwrap();
        assert!(copy_then_link(&from, &to).is_err(), "a name that is there is not replaced");
        assert_eq!(std::fs::read(&to).unwrap(), b"GGUF copy");
        assert!(!d.path().join("b.gguf.part").exists());
    }
}
