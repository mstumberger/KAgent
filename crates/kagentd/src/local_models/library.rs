//! The library on disk (local-models.md section 9): where a downloaded file goes, the files under
//! the folder and the ones the owner added from disk, each with its GGUF header.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{gguf, placement, settings::expand, LocalModels};

const MB: u64 = 1024 * 1024;
/// How deep a folder is searched: `<dir>/<author>/<repo>/<file>`.
const DEPTH: usize = 3;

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

/// Where `file` of `repo` (`author/repo`) goes: `<dir>/<author>/<repo>/<file>`. A file in a folder of
/// the repository keeps only its own name.
pub fn dest_path(dir: &Path, repo: &str, file: &str) -> Result<PathBuf, String> {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// Under the models folder.
    Downloaded,
    /// A file or folder the owner pointed at.
    Disk,
}

/// A model file found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub source: Source,
    /// A projector (`mmproj`) file sits next to it: the model reads images.
    pub has_projector: bool,
}

fn is_gguf(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
}

fn is_projector(p: &Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().contains("mmproj"))
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() && depth < DEPTH {
            walk(&p, depth + 1, out);
        } else if t.is_file() && is_gguf(&p) {
            out.push(p);
        }
    }
}

/// Every `.gguf` under `dir` (a folder, depth 3) or `dir` itself (a file); projector files are not models.
pub fn scan(root: &Path, source: Source) -> Vec<Found> {
    let mut files = Vec::new();
    if root.is_file() {
        if is_gguf(root) {
            files.push(root.to_path_buf());
        }
    } else {
        walk(root, 0, &mut files);
    }
    let projectors: Vec<PathBuf> = files.iter().filter(|p| is_projector(p)).cloned().collect();
    files
        .into_iter()
        .filter(|p| !is_projector(p))
        .map(|p| {
            let has_projector = projectors.iter().any(|m| m.parent() == p.parent());
            Found { path: p, source, has_projector }
        })
        .collect()
}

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

    /// Every model file: the folder's and the added ones, each once.
    pub fn found(&self) -> Vec<Found> {
        let mut all = scan(&self.models_dir(), Source::Downloaded);
        for p in AddedFile::load(&self.library_file()).paths {
            let path = expand(&p, self.home().as_deref());
            for f in scan(&path, Source::Disk) {
                if !all.iter().any(|a| a.path == f.path) {
                    all.push(f);
                }
            }
        }
        all
    }

    /// `GET /api/local-models/library`.
    pub async fn library_view(&self, offload: bool) -> Value {
        let machine = self.machine().await;
        let found = self.found();
        let paths = AddedFile::load(&self.library_file()).paths;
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
        json!({"dir": self.models_dir_view().await, "added": paths, "files": rows})
    }

    /// `DELETE /api/local-models/library/file {path, sizeMb}`: a file under the models folder, after the
    /// owner saw its size. A file added from disk is only forgotten, never deleted.
    pub async fn delete_file(&self, raw: &str, size_mb: u64) -> Result<(), super::pull::Refusal> {
        use super::pull::Refusal;
        let path = PathBuf::from(raw);
        let dir = self.models_dir();
        if !path.starts_with(&dir) || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(Refusal::Invalid("only files in the models folder are deleted here; a file added from disk is only forgotten (Forget)".into()));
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
        // The folders the download made go with the last file in them; the models folder stays.
        let mut up = path.parent().map(Path::to_path_buf);
        while let Some(d) = up.filter(|d| *d != dir && d.starts_with(&dir)) {
            if std::fs::remove_dir(&d).is_err() {
                break;
            }
            up = d.parent().map(Path::to_path_buf);
        }
        Ok(())
    }

    /// `POST /api/local-models/library/add {path}`: a GGUF file, or a folder with some.
    pub fn add_from_disk(&self, raw: &str) -> Result<usize, String> {
        let path = expand(raw.trim(), self.home().as_deref());
        if !path.is_absolute() {
            return Err(format!("\"{raw}\" is not an absolute path: type the whole path of the file or folder"));
        }
        if !path.exists() {
            return Err(format!("{} does not exist", path.display()));
        }
        let found = scan(&path, Source::Disk);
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
        assert_eq!(dest_path(d, "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF", "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf").unwrap(), PathBuf::from("/m/unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF/Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf"));
        assert_eq!(dest_path(d, "a/b", "BF16/x.gguf").unwrap(), PathBuf::from("/m/a/b/x.gguf"), "a folder of the repository is dropped");
        for (repo, file) in [("../b", "x.gguf"), ("a/..", "x.gguf"), ("a/b", ".."), ("a/b", "../x.gguf"), ("a/b", "x/.."), ("a", "x.gguf"), ("a/b/c", "x.gguf"), ("a/b", ".hidden.gguf"), ("/a/b", "x.gguf"), ("a/b", ""), ("a/b", "x\u{0}.gguf"), ("a/b", "x;rm.gguf")] {
            assert!(dest_path(d, repo, file).is_err(), "{repo} {file}");
        }
    }

    #[test]
    fn a_folder_is_scanned_three_levels_deep_and_projectors_are_not_models() {
        let d = tempfile::tempdir().unwrap();
        let deep = d.path().join("a/b");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("m-Q4.gguf"), b"x").unwrap();
        std::fs::write(deep.join("m.mmproj-f16.gguf"), b"x").unwrap();
        std::fs::write(deep.join("notes.txt"), b"x").unwrap();
        std::fs::write(d.path().join("top.GGUF"), b"x").unwrap();
        let too_deep = d.path().join("a/b/c/d");
        std::fs::create_dir_all(&too_deep).unwrap();
        std::fs::write(too_deep.join("lost.gguf"), b"x").unwrap();
        let found = scan(d.path(), Source::Downloaded);
        let names: Vec<_> = found.iter().map(|f| f.path.file_name().unwrap().to_str().unwrap().to_string()).collect();
        assert_eq!(names, vec!["m-Q4.gguf", "top.GGUF"], "{names:?}");
        assert!(found[0].has_projector && !found[1].has_projector);
        assert_eq!(scan(&deep.join("m-Q4.gguf"), Source::Disk).len(), 1, "a file is itself");
        assert!(scan(&deep.join("notes.txt"), Source::Disk).is_empty());
        assert!(scan(&d.path().join("missing"), Source::Disk).is_empty());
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
