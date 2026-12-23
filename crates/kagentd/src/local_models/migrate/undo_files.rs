//! A file of a run taken out again (local-models.md section 13D.4): a target goes when it is still the file the run placed, nothing
//! names its preset (no setting, profile or workflow), and it is not the last copy of the model (unless ticked).

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::apply_refs::strings;
use super::journal::{self, Line};
use super::preview_refs::ref_files;
use super::store::{self, Blob};
use super::targets;
use super::super::LocalModels;

/// Whether `text` holds `::<preset>` as a whole id (not a longer id that starts the same).
pub(super) fn names_preset(text: &str, preset: &str) -> bool {
    let needle = format!("::{preset}");
    text.match_indices(&needle).any(|(i, _)| text[i + needle.len()..].chars().next().is_none_or(|c| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))))
}

/// Whether Ollama's own blob of a copy is still there: `<ollama folder>/blobs/sha256-<hex>`, a regular file of `size` bytes.
fn ollama_blob_exists(ollama: &Path, sha: &str, size: u64) -> bool {
    let digest = format!("sha256:{sha}");
    let Some(hex) = store::hex_of(&digest) else { return false };
    let Ok(blobs) = std::fs::canonicalize(ollama.join("blobs")) else { return false };
    store::open_blob(&blobs, &Blob { hex: hex.to_string(), size }).is_ok()
}

/// What the files of one undo are looked at against.
pub(super) struct UndoCtx<'a> {
    pub lines: &'a [Line],
    /// Ollama's models folder of the run.
    pub ollama: &'a Path,
    /// The settings as they are saved now.
    pub settings: &'a Value,
    /// `(model, preset id)` of the run's router step.
    pub presets: &'a [(String, String)],
    pub delete_last: bool,
}

impl LocalModels {
    /// The first place that names the preset: a setting, a line of a profile or of a workflow.
    fn names_preset_at(&self, settings: &Value, preset: &str) -> Option<String> {
        let mut at: Option<String> = None;
        strings(settings, &mut Vec::new(), &mut |path, text| {
            if at.is_none() && names_preset(text, preset) {
                at = Some(super::refs::path_text(path));
            }
        });
        if at.is_some() {
            return at;
        }
        let (agents, workflows) = ref_files(self);
        for file in agents.iter().chain(&workflows) {
            let Ok(text) = std::fs::read_to_string(file) else { continue };
            if text.lines().any(|l| names_preset(l, preset)) {
                return Some(file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            }
        }
        None
    }

    /// A target goes when it is still the file the run placed, nothing names its preset, and it is not the last copy (unless ticked).
    pub(super) fn undo_file(&self, l: &Line, c: &UndoCtx<'_>, forget: &mut Vec<PathBuf>) -> Value {
        let (lines, ollama, settings, presets, delete_last) = (c.lines, c.ollama, c.settings, c.presets, c.delete_last);
        let Some(done) = journal::outcome(lines, l.seq) else { return Value::Null };
        let t = PathBuf::from(done.data["target"].as_str().unwrap_or_default());
        let what = t.display().to_string();
        let Some(meta) = std::fs::symlink_metadata(&t).ok() else {
            return json!({"kind": "file", "what": what, "result": "left", "why": "changed or gone since the run"});
        };
        // The journal is data: a path outside the run's own folder, or one that is not a .gguf, is never touched.
        if let Err(why) = self.journal_target_ok(&t) {
            return json!({"kind": "file", "what": what, "result": "left", "refused": true, "why": why});
        }
        let id = (done.data["dev"].as_u64().unwrap_or(0), done.data["ino"].as_u64().unwrap_or(0));
        let size = done.data["size"].as_u64().unwrap_or(u64::MAX);
        let same = meta.file_type().is_file() && targets::file_id(&t) == Some(id) && meta.len() == size;
        if !same {
            return json!({"kind": "file", "what": what, "result": "left", "why": "changed or gone since the run"});
        }
        let model = l.data["model"].as_str().unwrap_or_default();
        if let Some((_, preset)) = presets.iter().find(|(m, _)| m == model) {
            if let Some(at) = self.names_preset_at(settings, preset) {
                return json!({"kind": "file", "what": what, "result": "left", "why": format!("{at} names {preset}")});
            }
        }
        let last = if done.data["how"] == "link" {
            std::os::unix::fs::MetadataExt::nlink(&meta) == 1
        } else {
            // A copy is the last copy unless Ollama's blob is still there.
            !ollama_blob_exists(ollama, done.data["sha256"].as_str().unwrap_or_default(), size)
        };
        if last && !delete_last {
            return json!({"kind": "file", "what": what, "result": "left", "why": "Ollama's own copy is gone: this is the last copy (tick \"also delete the last copy\" to remove it)"});
        }
        match std::fs::remove_file(&t) {
            Ok(()) => {
                if let Some(folder) = t.parent() {
                    let _ = std::fs::remove_dir(folder);
                }
                forget.push(t);
                json!({"kind": "file", "what": what, "result": "undone"})
            }
            Err(e) => json!({"kind": "file", "what": what, "result": "left", "why": e.to_string()}),
        }
    }
}
