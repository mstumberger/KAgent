//! The library on disk (local-models.md section 9): where a downloaded file goes, the files under
//! the folder and the ones the owner added from disk, each with its GGUF header.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use kagent_core::models_folder::scan::{is_own_place, walk_root, OWN};
use kagent_core::models_folder::Want;

use super::{gguf, placement, settings::expand, LocalModels};

const MB: u64 = 1024 * 1024;

/// One part of a path under the folder: a Hub name part, never a way out of the folder.
pub fn safe_part(part: &str) -> Result<&str, String> {
    let ok = !part.is_empty()
        && part.len() <= 200
        && part != "."
        && part != ".."
        && !part.starts_with('.')
        && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '(' | ')' | ' ' | '=' | ',' | '[' | ']'));
    if ok {
        Ok(part)
    } else {
        Err(format!("\"{}\" is not a name KAgent writes to disk", part.chars().take(60).collect::<String>()))
    }
}

/// Where `file` of `repo` (`author/repo`) goes: `<dir>/kagent/hf/<author>/<repo>/<file>`, KAgent's own folder in a models folder shared with
/// other programs (`models-folder.md` section 4). A file in a folder of the repository keeps only its own name.
pub fn dest_path(dir: &Path, repo: &str, file: &str) -> Result<PathBuf, String> {
    author_repo_file(&dir.join(kagent_core::models_folder::scan::OWN).join("hf"), repo, file)
}

/// `<dir>/<author>/<repo>/<file>` from checked parts (`dest_path` builds it under `<dir>/kagent/hf`).
fn author_repo_file(dir: &Path, repo: &str, file: &str) -> Result<PathBuf, String> {
    let (author, name) = repo.split_once('/').ok_or_else(|| format!("\"{repo}\" is not author/repository"))?;
    if name.contains('/') {
        return Err(format!("\"{repo}\" is not author/repository"));
    }
    if file.split('/').any(|p| matches!(p, "" | "." | "..")) {
        return Err(format!("\"{file}\" is not a path inside a repository"));
    }
    let base = file.rsplit('/').next().unwrap_or("");
    Ok(dir.join(safe_part(author)?).join(safe_part(name)?).join(safe_part(base)?))
}

/// The free space in MB at `path` or its nearest folder that exists, from `df -Pk`.
pub async fn free_mb_at(path: &Path) -> Option<u64> {
    let mut at = path.to_path_buf();
    while !at.exists() {
        if !at.pop() {
            return None;
        }
    }
    let out = kagent_core::footprint::tokio_command("df").arg("-Pk").arg(&at).output().await.ok()?;
    super::pull::parse_df_free_mb(&String::from_utf8_lossy(&out.stdout))
}

pub use super::library_scan::{scan, Found, Source};
use super::library_scan::{is_gguf, models_of};

/// The paths the owner added from disk (`<data>/models/library.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddedFile {
    #[serde(default = "one")]
    pub schema_version: u32,
    #[serde(default)]
    pub paths: Vec<String>,
}

fn one() -> u32 {
    1
}

impl AddedFile {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        kagent_core::atomic::write(path, serde_json::to_string_pretty(self).unwrap_or_default().as_bytes())
    }
}

/// Roles the header suggests (local-models.md section 9); the owner corrects them in Settings -> Models.
pub fn guess_roles(h: Option<&gguf::Header>, has_projector: bool) -> Vec<&'static str> {
    let arch = h.map(|h| h.architecture.to_ascii_lowercase()).unwrap_or_default();
    if arch.contains("bert") {
        return vec!["embedding"];
    }
    let mut roles = vec!["chat"];
    if has_projector || arch.ends_with("vl") || arch.contains("vision") {
        roles.push("vision");
    }
    roles
}

type HeaderCache = std::sync::Mutex<HashMap<(PathBuf, u64, Option<SystemTime>), Result<gguf::Header, String>>>;

fn cache() -> &'static HeaderCache {
    static C: std::sync::OnceLock<HeaderCache> = std::sync::OnceLock::new();
    C.get_or_init(Default::default)
}

/// The header of a file, read once per size and modification time.
pub fn header_of(path: &Path) -> Result<gguf::Header, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("the file cannot be read ({e})"))?;
    let key = (path.to_path_buf(), meta.len(), meta.modified().ok());
    if let Some(h) = cache().lock().unwrap().get(&key) {
        return h.clone();
    }
    let h = gguf::read(path).map_err(|e| e.to_string());
    let mut c = cache().lock().unwrap();
    if c.len() > 512 {
        c.clear();
    }
    c.insert(key, h.clone());
    h
}

impl LocalModels {
    pub fn home(&self) -> Option<String> {
        self.dirs.home.clone()
    }

    /// Where the file of `repo` is when it is installed: its one place under `<dir>/kagent/hf` (`dest_path`). A file of the layout before it
    /// is not looked for: the Move brings it there (models-folder.md section 8.1).
    pub(crate) fn hub_place(&self, dir: &Path, repo: &str, file: &str) -> Result<PathBuf, String> {
        dest_path(dir, repo, file)
    }

    /// The folder of downloaded models now (`settings.models.dir`).
    pub fn models_dir(&self) -> PathBuf {
        self.settings.read().unwrap().models_config().resolve(self.home().as_deref())
    }

    fn library_file(&self) -> PathBuf {
        self.dirs.data.join("models").join("library.json")
    }

    /// `modelsDir` of `GET /api/local-models`.
    pub async fn models_dir_view(&self) -> Value {
        let dir = self.models_dir();
        let setting = self.settings.read().unwrap().models_config().dir;
        let free = match &self.disk {
            super::Disk::Fixed(v) => *v,
            super::Disk::Probe => free_mb_at(&dir).await,
        };
        json!({"path": dir, "setting": setting, "isDefault": setting.trim().is_empty(), "exists": dir.is_dir(), "freeMb": free})
    }

    /// Every model file: the folder's and the added ones, each once, each admitted by the models folder (`models-folder.md` section 3):
    /// nothing when the folder is not ready, and an added path outside it is never offered. KAgent's own files are `Source::Downloaded`;
    /// another program's are `Source::Foreign`: used in place, never removed.
    pub fn found(&self) -> Vec<Found> {
        self.found_scan().0
    }

    /// `found`, how many directory entries were read when the scan stopped at its cap (the folder was searched in part), and KAgent's own
    /// files that are not in the folder's layout (outside `<root>/kagent/`): those are NOT loaded until the Move brings them under
    /// `kagent/` (models-folder.md sections 4 and 8.1).
    pub fn found_scan(&self) -> (Vec<Found>, Option<usize>, Vec<PathBuf>) {
        let Ok(root) = self.models_root() else { return (Vec::new(), None, Vec::new()) };
        let admitted = |f: &Found| root.admit(&f.path, Want::File).is_ok();
        let walked = walk_root(root.path(), &is_gguf);
        let cut = walked.cut.then_some(walked.entries);
        let recorded = if walked.files.iter().any(|(_, own)| !own) { self.recorded_files() } else { Default::default() };
        let mut not_in_layout = Vec::new();
        let sourced: Vec<(PathBuf, Source)> = walked
            .files
            .into_iter()
            .filter_map(|(p, own)| {
                if own {
                    return Some((p, Source::Downloaded));
                }
                if recorded.contains(&p) || crate::training::register::provenance_of(&p).is_some() {
                    not_in_layout.push(p);
                    return None;
                }
                Some((p, Source::Foreign))
            })
            .collect();
        let mut all: Vec<Found> = models_of(sourced).into_iter().filter(admitted).collect();
        for p in AddedFile::load(&self.library_file()).paths {
            let path = expand(&p, self.home().as_deref());
            for f in scan(&path, Source::Disk).into_iter().filter(admitted) {
                if !all.iter().any(|a| a.path == f.path) {
                    all.push(f);
                }
            }
        }
        (all, cut, not_in_layout)
    }

    /// Whether KAgent made the file at `path`: it lies under `<root>/kagent/`, or KAgent's own records say so (a download or link of an
    /// install made before that folder existed, a migration's target, a trained model's folder). A file's name or place outside
    /// `kagent/` never says it (`models-folder.md` section 4).
    pub(crate) fn kagent_made(&self, root: &Path, path: &Path) -> bool {
        is_own_place(root, path) || self.recorded_files().contains(path) || crate::training::register::provenance_of(path).is_some()
    }

    /// The added paths that are not used: outside the models folder (or the folder is not ready).
    fn added_outside(&self, paths: &[String]) -> Vec<String> {
        let root = self.models_root().ok();
        let want = |p: &Path| if p.is_dir() { Want::Folder } else { Want::File };
        paths.iter().filter(|p| root.as_ref().is_none_or(|r| { let path = expand(p, self.home().as_deref()); r.admit(&path, want(&path)).is_err() })).cloned().collect()
    }

    /// `GET /api/local-models/library`.
    pub async fn library_view(&self, offload: bool) -> Value {
        let machine = self.machine().await;
        let (found, cut, not_in_layout) = self.found_scan();
        let paths = AddedFile::load(&self.library_file()).paths;
        let models = self.models_dir();
        let files = tokio::task::spawn_blocking(move || {
            found
                .into_iter()
                .map(|f| {
                    let size = std::fs::metadata(&f.path).map(|m| m.len()).unwrap_or(0);
                    let header = header_of(&f.path);
                    (f, size, header)
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let router = self.router_models().await;
        let rows: Vec<Value> = files
            .into_iter()
            .map(|(f, size, header)| {
                let size_mb = size / MB;
                let path_text = f.path.to_string_lossy().into_owned();
                let ollama_name = self.ollama_name_of(&path_text);
                let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let h = header.as_ref().ok();
                let sparse = placement::is_sparse(h.and_then(|h| h.name.as_deref()).unwrap_or(&name), h.and_then(|h| h.expert_count));
                let place = placement::place(placement::need_for_file(size_mb), &machine.gpus, machine.ram_free_mb, machine.ram_total_mb, offload || sparse);
                json!({
                    "path": f.path, "name": name, "sizeMb": size_mb, "source": f.source,
                    "belongsTo": (f.source == Source::Foreign).then(|| f.path.strip_prefix(&models).ok().and_then(|r| r.components().next()).map(|c| c.as_os_str().to_string_lossy().into_owned())).flatten(),
                    "header": h, "headerError": header.as_ref().err(), "sizeLabel": h.and_then(gguf::size_text),
                    "roles": guess_roles(h, f.has_projector), "hasProjector": f.has_projector,
                    "sparse": sparse, "placement": place,
                    "ollama": {"registered": ollama_name.is_some(), "name": ollama_name},
                    "needsLlama": matches!(place.class, placement::Class::AllCards | placement::Class::Offload),
                    "router": Self::router_row(&router, &f.path),
                    "measured": self.measured_of(&path_text),
                    "trained": crate::training::register::provenance_of(&f.path),
                })
            })
            .collect();
        json!({"dir": self.models_dir_view().await, "outside": self.added_outside(&paths), "added": paths, "files": rows, "searchedInPart": cut, "notInLayout": not_in_layout})
    }

    /// `DELETE /api/local-models/library/file {path, sizeMb}`: a file under the models folder, after the
    /// owner saw its size. A file added from disk is only forgotten, never deleted.
    pub async fn delete_file(&self, raw: &str, size_mb: u64) -> Result<(), super::pull::Refusal> {
        use super::pull::Refusal;
        // A Move brings files while this runs: a file removed now would fail its steps (fix round D).
        if let Some(why) = self.models_busy() {
            return Err(Refusal::Conflict(why));
        }
        let path = PathBuf::from(raw);
        let root = self.models_root().map_err(|u| Refusal::Conflict(u.to_string()))?;
        let dir = root.path().to_path_buf();
        if !path.starts_with(&dir) || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(Refusal::Invalid("only files in the models folder are deleted here; a file added from disk is only forgotten (Forget)".into()));
        }
        root.admit(&path, Want::File).map_err(|r| Refusal::Invalid(r.to_string()))?;
        // Another program's file is used where it is and never removed (models-folder.md section 4).
        if !self.kagent_made(&dir, &path) {
            return Err(Refusal::Invalid(format!("{} belongs to another program: KAgent uses it where it is and never removes it", path.display())));
        }
        if !is_gguf(&path) {
            return Err(Refusal::Invalid(format!("{} is not a .gguf file", path.display())));
        }
        let meta = std::fs::metadata(&path).map_err(|_| Refusal::Missing(format!("{} does not exist", path.display())))?;
        let real_mb = meta.len() / MB;
        if real_mb != size_mb {
            return Err(Refusal::Conflict(format!("the file is {real_mb} MB, not {size_mb} MB: look at the library again before deleting")));
        }
        // A model registered with Ollama is unregistered first, and the router's model of it unloaded (when it runs; nothing else).
        if self.ollama_name_of(raw).is_some() {
            self.unregister_ollama(raw).await?;
        }
        if let (Some(id), Some(_)) = (self.preset_of(raw), self.router_access()) {
            let _ = self.router_unload(&id).await;
        }
        std::fs::remove_file(&path).map_err(|e| Refusal::Upstream(format!("{} could not be deleted ({e})", path.display())))?;
        // A deleted file is no longer one to link (local-models.md section 13B.3).
        self.forget_checked(std::slice::from_ref(&path));
        // The folders the download made go with the last file in them, under KAgent's own folder only; the models folder stays.
        let own = dir.join(OWN);
        let mut up = path.parent().map(Path::to_path_buf);
        while let Some(d) = up.filter(|d| *d != own && d.starts_with(&own)) {
            if std::fs::remove_dir(&d).is_err() {
                break;
            }
            up = d.parent().map(Path::to_path_buf);
        }
        Ok(())
    }

    /// `POST /api/local-models/library/add {path}`: a GGUF file, or a folder with some, inside the models folder only
    /// (`models-folder.md` section 3).
    pub fn add_from_disk(&self, raw: &str) -> Result<usize, String> {
        if let Some(why) = self.models_busy() {
            return Err(why);
        }
        let path = expand(raw.trim(), self.home().as_deref());
        if !path.is_absolute() {
            return Err(format!("\"{raw}\" is not an absolute path: type the whole path of the file or folder"));
        }
        if !path.exists() {
            return Err(format!("{} does not exist", path.display()));
        }
        let root = self.models_root().map_err(|u| u.to_string())?;
        root.admit(&path, if path.is_dir() { Want::Folder } else { Want::File }).map_err(|r| r.to_string())?;
        let found: Vec<Found> = scan(&path, Source::Disk).into_iter().filter(|f| root.admit(&f.path, Want::File).is_ok()).collect();
        if found.is_empty() {
            return Err(if path.is_file() { format!("{} is not a .gguf file", path.display()) } else { format!("no .gguf file under {} (three levels are searched)", path.display()) });
        }
        let file = self.library_file();
        let mut added = AddedFile::load(&file);
        let text = path.to_string_lossy().into_owned();
        if !added.paths.contains(&text) {
            added.paths.push(text);
            added.save(&file).map_err(|e| format!("the list could not be saved ({e})"))?;
        }
        Ok(found.len())
    }

    /// `DELETE /api/local-models/library/add {path}`: the path leaves the list, the file stays.
    pub fn forget_from_disk(&self, raw: &str) -> Result<(), String> {
        let file = self.library_file();
        let mut added = AddedFile::load(&file);
        let before = added.paths.len();
        added.paths.retain(|p| p != raw.trim());
        if added.paths.len() == before {
            return Err(format!("{raw} is not in the list of added paths"));
        }
        added.save(&file).map_err(|e| format!("the list could not be saved ({e})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_author_repo_file_and_nothing_escapes() {
        let d = Path::new("/m");
        assert_eq!(dest_path(d, "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF", "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf").unwrap(), PathBuf::from("/m/kagent/hf/unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF/Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf"));
        assert_eq!(dest_path(d, "a/b", "BF16/x.gguf").unwrap(), PathBuf::from("/m/kagent/hf/a/b/x.gguf"), "a folder of the repository is dropped");
        for (repo, file) in [("../b", "x.gguf"), ("a/..", "x.gguf"), ("a/b", ".."), ("a/b", "../x.gguf"), ("a/b", "x/.."), ("a", "x.gguf"), ("a/b/c", "x.gguf"), ("a/b", ".hidden.gguf"), ("/a/b", "x.gguf"), ("a/b", ""), ("a/b", "x\u{0}.gguf"), ("a/b", "x;rm.gguf")] {
            assert!(dest_path(d, repo, file).is_err(), "{repo} {file}");
        }
    }

    #[test]
    fn roles_come_from_the_header() {
        let h = |a: &str| gguf::Header { architecture: a.into(), ..Default::default() };
        assert_eq!(guess_roles(Some(&h("llama")), false), vec!["chat"]);
        assert_eq!(guess_roles(Some(&h("qwen3vl")), false), vec!["chat", "vision"]);
        assert_eq!(guess_roles(Some(&h("llama")), true), vec!["chat", "vision"]);
        assert_eq!(guess_roles(Some(&h("nomic-bert")), false), vec!["embedding"]);
        assert_eq!(guess_roles(None, false), vec!["chat"]);
    }

    #[test]
    fn the_added_list_round_trips_and_a_damaged_file_is_empty() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("models/library.json");
        assert!(AddedFile::load(&p).paths.is_empty());
        AddedFile { schema_version: 1, paths: vec!["/a".into()] }.save(&p).unwrap();
        assert_eq!(AddedFile::load(&p).paths, vec!["/a"]);
        std::fs::write(&p, "{ not json").unwrap();
        assert!(AddedFile::load(&p).paths.is_empty());
    }
}
