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

/// A file or a folder moved INTO the models folder: every file lands where the guard allows (`destination`: only below `kagent/`,
/// folders made below the root only, never through a link); a rename, else a copy and a removal (another file system).
fn mv(root: &ModelsRoot, from: &Path, to: &Path) -> Result<(), String> {
    if from.is_dir() {
        for e in std::fs::read_dir(from).map_err(|e| e.to_string())? {
            let e = e.map_err(|e| e.to_string())?;
            mv(root, &e.path(), &to.join(e.file_name()))?;
        }
        return std::fs::remove_dir_all(from).map_err(|e| e.to_string());
    }
    let to = root.destination(to).map_err(|r| r.to_string())?;
    if std::fs::rename(from, &to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, &to).map_err(|e| e.to_string())?;
    std::fs::remove_file(from).map_err(|e| e.to_string())
}

/// Move the adapter and the GGUF to their folder in the models folder and write the provenance. The GGUF's new path.
pub fn place(root: &ModelsRoot, config: &RunConfig, state: &State, gguf: &Path, adapter: Option<&Path>) -> Result<PathBuf, String> {
    let name = label(config, state);
    let dir = root.own(&Path::new("trained").join(&name)).map_err(|e| format!("{} could not be made: {e}", model_dir(root, &name).display()))?;
    let target = dir.join(format!("{name}.gguf"));
    mv(root, gguf, &target).map_err(|e| format!("the GGUF could not be moved: {e}"))?;
    if let Some(a) = adapter.filter(|a| a.exists()) {
        let old = root.own(&Path::new("trained").join(&name).join("adapter")).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(old);
        mv(root, a, &dir.join("adapter")).map_err(|e| format!("the adapter could not be moved: {e}"))?;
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
        let gguf = place(&root, &config, &st, &out.join("m.gguf"), Some(&out.join("adapter"))).unwrap();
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
}
