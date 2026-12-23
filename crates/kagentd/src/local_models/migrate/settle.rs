//! A stop between a step and its journal line (local-models.md section 13D.4): a file that is in place but has no `done` line is
//! recognised by what it is (the blob's inode for a link, its SHA-256 for a copy), gets its line and its `shards.json` entry, and so
//! is taken out by an undo and found by a continue (which would otherwise make a second copy in another folder).

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::files::{How, Placed};
use super::journal::{self, Journal, Line};
use super::store;
use super::super::download_run::sha256_file;
use super::super::LocalModels;

impl LocalModels {
    /// Whether a path the journal names may be removed by an undo: a `.gguf` inside `<models.dir>/kagent/from-ollama` (or, for a migration
    /// made before the models folder was shared, `<models.dir>/from-ollama`), reached through no link and no `..`. The journal is a file
    /// on disk, so it is data, never a path to trust.
    pub(super) fn journal_target_ok(&self, t: &Path) -> Result<(), String> {
        let models = self.models_dir();
        let inside = [models.join("kagent").join("from-ollama"), models.join("from-ollama")].iter().any(|from| t.strip_prefix(from).is_ok() && super::super::shards::inside(t, &models) && super::super::shards::inside(t, from));
        if inside && t.extension().is_some_and(|e| e == "gguf") {
            Ok(())
        } else {
            Err(format!("the journal names {}, which is not a .gguf inside the models folder's from-ollama folder: refused", t.display()))
        }
    }

    /// The file a `file` intent without an outcome left in place, when it is the placed file of that blob.
    fn placed_without_line(&self, l: &Line, ollama: &Path) -> Option<Placed> {
        let target = PathBuf::from(l.data["target"].as_str()?);
        let hex = l.data["blob"].as_str()?;
        store::hex_of(&format!("sha256:{hex}"))?;
        self.journal_target_ok(&target).ok()?;
        let meta = std::fs::symlink_metadata(&target).ok().filter(|m| m.file_type().is_file())?;
        let blobs = std::fs::canonicalize(ollama.join("blobs")).ok()?;
        let blob = std::fs::symlink_metadata(blobs.join(format!("sha256-{hex}"))).ok().filter(|m| m.file_type().is_file());
        let how = if blob.is_some_and(|b| (b.dev(), b.ino()) == (meta.dev(), meta.ino())) {
            How::Link
        } else if sha256_file(&target).ok()? == hex {
            How::Copy
        } else {
            return None;
        };
        Some(Placed { target, dev: meta.dev(), ino: meta.ino(), size: meta.len(), sha256: hex.to_string(), how })
    }

    /// Give every `file` intent of the run that has no outcome and is in place its `done` line and its `shards.json` entry. The caller
    /// holds the migration lock.
    pub(super) fn settle_journal(&self, dir: &Path, ollama: &Path) {
        let lines = journal::read(dir);
        let open: Vec<&Line> = lines.iter().filter(|l| l.phase == "intent" && l.step == "file" && journal::outcome(&lines, l.seq).is_none()).collect();
        if open.is_empty() {
            return;
        }
        let Ok(mut j) = Journal::open(dir) else { return };
        for l in open {
            let Some(p) = self.placed_without_line(l, ollama) else { continue };
            if j.done(l.seq, "file", json!(p)).is_ok() {
                self.record_checked(&p.target, &p.sha256);
            }
        }
    }
}
