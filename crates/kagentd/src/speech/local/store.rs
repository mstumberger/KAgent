//! Where the local speech files live and what KAgent knows of them (local-speech.md section 5). The RECORDS stay in `<data>/speech/`
//! (0700, the user's, not writable by others): `installed.json`, what Install put there per engine and choice; `known.json`, the SHA-256
//! and size of the first download of each address (trust on first use), which Remove keeps; `run/`, the work folders. The model and voice
//! FILES live in the models folder, `<models>/kagent/speech/whisper/<file>` and `speech/piper/<voice>/<file>` (models-folder.md section
//! 4): every path to one is asked of the models folder's guard, so a folder that is not ready means nothing is found and nothing is made.

use std::collections::BTreeMap;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::engines::plain_name;
use crate::local_models::root::ModelsLink;
use kagent_core::models_folder::Want;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstalledFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstalledChoice {
    pub engine: String,
    pub choice: String,
    pub files: Vec<InstalledFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Installed {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    choices: Vec<InstalledChoice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Known {
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct KnownFile {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    files: BTreeMap<String, Known>,
}

pub struct Store {
    /// `<data>/speech`: the records and the work folders, not model files.
    pub root: PathBuf,
    /// The models folder, where the model files are.
    link: ModelsLink,
}

impl Store {
    pub fn new(root: PathBuf, link: ModelsLink) -> Self {
        Self { root, link }
    }

    /// Where the models folder is asked for, by the speech engine and by Install.
    pub fn models_root(&self) -> Result<kagent_core::models_folder::ModelsRoot, String> {
        self.link.models_root()
    }

    pub fn models_root_to_write(&self) -> Result<kagent_core::models_folder::ModelsRoot, String> {
        self.link.models_root_to_write()
    }

    /// `<models>/kagent/speech`, when the models folder is ready (nothing is made).
    fn files_dir(&self) -> Result<PathBuf, String> {
        Ok(self.models_root()?.path().join("kagent").join("speech"))
    }

    /// Make `<data>/speech/` (0700) if it is not there, and check it: a folder, the user's, not writable by group or others.
    pub fn ensure_root(&self) -> Result<(), String> {
        if !self.root.exists() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.root).map_err(|e| format!("{} could not be made ({e})", self.root.display()))?;
            let _ = std::fs::set_permissions(&self.root, std::fs::Permissions::from_mode(0o700));
        }
        private_dir(&self.root)
    }

    /// The folder of a choice's files: `whisper/` for every model, `piper/<voice>/` for a voice, under `<models>/kagent/speech`.
    pub fn choice_dir(&self, engine: &str, choice: &str) -> Result<PathBuf, String> {
        plain_name(engine)?;
        plain_name(choice)?;
        let files = self.files_dir()?;
        Ok(if engine == "piper" { files.join("piper").join(choice) } else { files.join(engine) })
    }

    pub fn dest(&self, engine: &str, choice: &str, file: &str) -> Result<PathBuf, String> {
        plain_name(file)?;
        Ok(self.choice_dir(engine, choice)?.join(file))
    }

    /// Make the choice's folder (0700) under `<models>/kagent/speech`, through the models folder's guard (never above `kagent/`, never
    /// through a link, never the models folder itself), and the records folder in the data folder.
    pub fn make_choice_dir(&self, engine: &str, choice: &str) -> Result<PathBuf, String> {
        plain_name(engine)?;
        plain_name(choice)?;
        self.ensure_root()?;
        let root = self.models_root_to_write()?;
        let rel = if engine == "piper" { Path::new("speech").join("piper").join(choice) } else { Path::new("speech").join(engine) };
        root.own(&rel).map_err(|r| r.to_string())
    }

    fn installed_path(&self) -> PathBuf {
        self.root.join("installed.json")
    }

    fn known_path(&self) -> PathBuf {
        self.root.join("known.json")
    }

    /// `installed.json`: missing is empty; one that cannot be read or is not valid is refused with its name, never taken as empty and
    /// written over (security review 2, N7), as `known.json` is.
    fn read_installed(&self) -> Result<Installed, String> {
        let path = self.installed_path();
        match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Installed::default()),
            Err(e) => Err(format!("{} cannot be read ({e}): nothing is installed or removed until it can be", path.display())),
            Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{} is not valid ({e}): fix it or move it away; nothing is installed or removed until then", path.display())),
        }
    }

    fn write_installed(&self, i: &Installed) -> Result<(), String> {
        self.ensure_root()?;
        kagent_core::atomic::write(&self.installed_path(), serde_json::to_string_pretty(i).unwrap_or_default().as_bytes()).map_err(|e| format!("installed.json could not be written ({e})"))
    }

    /// What Install put there, every choice.
    pub fn installed(&self) -> Result<Vec<InstalledChoice>, String> {
        Ok(self.read_installed()?.choices)
    }

    /// The record of one choice, when it is complete and its files are still there with their sizes.
    pub fn complete(&self, engine: &str, choice: &str, names: &[&str]) -> Option<InstalledChoice> {
        let c = self.installed().ok()?.into_iter().find(|c| c.engine == engine && c.choice == choice)?;
        let all = names.iter().all(|n| c.files.iter().any(|f| f.name == *n && self.dest(engine, choice, n).ok().and_then(|p| std::fs::symlink_metadata(p).ok()).is_some_and(|m| m.is_file() && m.len() == f.size)));
        all.then_some(c)
    }

    /// Add one finished file to the record of its choice.
    pub fn add_file(&self, engine: &str, choice: &str, file: InstalledFile) -> Result<(), String> {
        let mut i = self.read_installed()?;
        i.schema_version = 1;
        let at = match i.choices.iter().position(|c| c.engine == engine && c.choice == choice) {
            Some(n) => n,
            None => {
                i.choices.push(InstalledChoice { engine: engine.into(), choice: choice.into(), files: Vec::new() });
                i.choices.len() - 1
            }
        };
        let files = &mut i.choices[at].files;
        files.retain(|f| f.name != file.name);
        files.push(file);
        self.write_installed(&i)
    }

    /// Delete exactly the files the record names for a choice, and the `.part` files of `parts` (the catalog's names: a download that
    /// was stopped), then the choice's folder only if it is empty. Returns the bytes freed. A file KAgent did not put there is never
    /// touched, even one with a catalog name.
    pub fn remove_choice(&self, engine: &str, choice: &str, parts: &[&str]) -> Result<u64, String> {
        let mut i = self.read_installed()?;
        let recorded: Vec<String> = i.choices.iter().filter(|c| c.engine == engine && c.choice == choice).flat_map(|c| c.files.iter().map(|f| f.name.clone())).collect();
        let mut doomed = Vec::new();
        for name in &recorded {
            doomed.push(self.dest(engine, choice, name)?);
        }
        for name in recorded.iter().map(String::as_str).chain(parts.iter().copied()) {
            doomed.push(crate::local_models::download::part_path(&self.dest(engine, choice, name)?.to_string_lossy()));
        }
        let mut freed = 0;
        let root = self.models_root()?;
        for p in &doomed {
            if let Ok(m) = std::fs::symlink_metadata(p) {
                if !m.is_file() {
                    continue;
                }
                // Only a plain file inside the models folder, by its real path (a folder swapped for a link in between is refused).
                let real = root.admit(p, Want::File).map_err(|r| r.to_string())?.real;
                std::fs::remove_file(&real).map_err(|e| format!("{} could not be deleted ({e})", real.display()))?;
                freed += m.len();
            }
        }
        i.choices.retain(|c| !(c.engine == engine && c.choice == choice));
        i.schema_version = 1;
        self.write_installed(&i)?;
        let dir = self.choice_dir(engine, choice)?;
        if root.admit(&dir, Want::Folder).is_ok() && std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none()) {
            let _ = std::fs::remove_dir(&dir);
        }
        Ok(freed)
    }

    /// At start: the run folders (`run/run-*`) a run left behind when the daemon stopped in the middle of it are deleted (NIT 15).
    /// Answers how many.
    pub fn sweep_runs(&self) -> usize {
        let mut n = 0;
        // Only a real folder of the user's: a link there is never followed (security review 2, N6).
        let run = self.root.join("run");
        if !std::fs::symlink_metadata(&run).is_ok_and(|m| m.is_dir() && m.uid() == kagent_core::sandbox::grants::uid()) {
            return 0;
        }
        for e in std::fs::read_dir(&run).into_iter().flatten().flatten() {
            let is_run = e.file_name().to_string_lossy().starts_with("run-");
            if is_run && e.file_type().is_ok_and(|t| t.is_dir()) && std::fs::remove_dir_all(e.path()).is_ok() {
                n += 1;
            }
        }
        n
    }

    /// `known.json`: missing is empty; a file that cannot be read or is not valid is refused with its name, never taken as empty (it
    /// would then be written over and every recorded fingerprint lost).
    fn read_known(&self) -> Result<KnownFile, String> {
        let path = self.known_path();
        match std::fs::read_to_string(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(KnownFile::default()),
            Err(e) => Err(format!("{} cannot be read ({e}): nothing is downloaded until it can be, so no recorded fingerprint is lost", path.display())),
            Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{} is not valid ({e}): fix it or move it away; nothing is downloaded until then", path.display())),
        }
    }

    fn write_known(&self, k: &KnownFile) -> Result<(), String> {
        kagent_core::atomic::write(&self.known_path(), serde_json::to_string_pretty(k).unwrap_or_default().as_bytes()).map_err(|e| format!("known.json could not be written ({e})"))
    }

    /// The hash and size recorded for an address, if it was downloaded before.
    pub fn known(&self, url: &str) -> Result<Option<Known>, String> {
        Ok(self.read_known()?.files.get(url).cloned())
    }

    /// Record the first download of an address. A second record of another hash is refused (it never replaces the first).
    pub fn remember(&self, url: &str, known: Known) -> Result<(), String> {
        self.ensure_root()?;
        let mut k = self.read_known()?;
        if let Some(old) = k.files.get(url) {
            return if old.sha256 == known.sha256 { Ok(()) } else { Err("the file differs from the one downloaded before".into()) };
        }
        k.schema_version = 1;
        k.files.insert(url.to_string(), known);
        self.write_known(&k)
    }

    /// Forget the recorded fingerprint of an address: only on the owner's tick at Remove ("also forget the recorded fingerprint"), to
    /// accept a genuine new version of the file upstream.
    pub fn forget(&self, url: &str) -> Result<(), String> {
        let mut k = self.read_known()?;
        if k.files.remove(url).is_some() {
            self.write_known(&k)?;
        }
        Ok(())
    }
}

/// A folder that is the user's and that no one else can write to.
fn private_dir(dir: &Path) -> Result<(), String> {
    let m = std::fs::symlink_metadata(dir).map_err(|e| format!("{} cannot be read ({e})", dir.display()))?;
    if !m.is_dir() {
        return Err(format!("{} is not a folder", dir.display()));
    }
    if m.uid() != kagent_core::sandbox::grants::uid() {
        return Err(format!("{} is not yours", dir.display()));
    }
    if m.mode() & 0o022 != 0 {
        return Err(format!("{} can be written by others: KAgent will not put programs' files there", dir.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_kept_and_remove_deletes_only_its_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::new(dir.path().join("speech"), ModelsLink::at(&dir.path().join("models")));
        let d = s.make_choice_dir("piper", "sl_SI-artur-medium").unwrap();
        assert_eq!(std::fs::metadata(&s.root).unwrap().mode() & 0o777, 0o700);
        std::fs::write(d.join("a.onnx"), b"aaaa").unwrap();
        std::fs::write(d.join("neighbour.txt"), b"mine").unwrap();
        s.add_file("piper", "sl_SI-artur-medium", InstalledFile { name: "a.onnx".into(), size: 4, sha256: "x".into() }).unwrap();
        assert!(s.complete("piper", "sl_SI-artur-medium", &["a.onnx"]).is_some());
        assert!(s.complete("piper", "sl_SI-artur-medium", &["a.onnx", "b.json"]).is_none(), "a missing file is not complete");
        std::fs::write(d.join("a.onnx"), b"aaaaa").unwrap();
        assert!(s.complete("piper", "sl_SI-artur-medium", &["a.onnx"]).is_none(), "another size is not the file that was installed");
        assert_eq!(s.remove_choice("piper", "sl_SI-artur-medium", &[]).unwrap(), 5);
        assert!(!d.join("a.onnx").exists() && d.join("neighbour.txt").exists(), "the planted neighbour survives, and so does its folder");
        assert!(s.installed().unwrap().is_empty());
        assert!(s.dest("piper", "../x", "a").is_err() && s.dest("whisper", "base", "../../x").is_err());
    }

    #[test]
    fn the_first_hash_of_an_address_is_kept_and_another_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::new(dir.path().join("speech"), ModelsLink::at(&dir.path().join("models")));
        assert!(s.known("https://x/a").unwrap().is_none());
        s.remember("https://x/a", Known { sha256: "aa".into(), size: 2 }).unwrap();
        s.remember("https://x/a", Known { sha256: "aa".into(), size: 2 }).unwrap();
        assert!(s.remember("https://x/a", Known { sha256: "bb".into(), size: 2 }).is_err());
        assert_eq!(s.known("https://x/a").unwrap().unwrap().sha256, "aa");
        // Only the owner's tick at Remove forgets it; then another file is taken.
        s.forget("https://x/a").unwrap();
        s.remember("https://x/a", Known { sha256: "bb".into(), size: 2 }).unwrap();
    }

    #[test]
    fn leftover_run_folders_are_swept_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::new(dir.path().join("speech"), ModelsLink::at(&dir.path().join("models")));
        let run = dir.path().join("speech/run");
        std::fs::create_dir_all(run.join("run-abc/sub")).unwrap();
        std::fs::write(run.join("run-abc/sub/in.wav"), b"x").unwrap();
        std::fs::create_dir_all(run.join("keep")).unwrap();
        std::fs::write(run.join("run-file"), b"x").unwrap();
        assert_eq!(s.sweep_runs(), 1);
        assert!(!run.join("run-abc").exists() && run.join("keep").exists() && run.join("run-file").exists());
        assert_eq!(Store::new(dir.path().join("none"), ModelsLink::default()).sweep_runs(), 0);
        // N6: a run folder that is a link is never followed.
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("run-victim")).unwrap();
        let s2 = Store::new(dir.path().join("speech2"), ModelsLink::default());
        std::fs::create_dir_all(dir.path().join("speech2")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, dir.path().join("speech2/run")).unwrap();
        assert_eq!(s2.sweep_runs(), 0);
        assert!(elsewhere.join("run-victim").exists(), "nothing behind the link was deleted");
    }

    /// N7: an installed.json that cannot be read is refused and kept, never read as empty and written over.
    #[test]
    fn an_installed_file_that_cannot_be_read_is_refused_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::new(dir.path().join("speech"), ModelsLink::at(&dir.path().join("models")));
        s.add_file("whisper", "tiny", InstalledFile { name: "ggml-tiny.bin".into(), size: 1, sha256: "aa".into() }).unwrap();
        let path = dir.path().join("speech/installed.json");
        std::fs::write(&path, "[ broken").unwrap();
        assert!(s.installed().unwrap_err().contains("installed.json"));
        let e = s.add_file("whisper", "base", InstalledFile { name: "ggml-base.bin".into(), size: 1, sha256: "bb".into() }).unwrap_err();
        assert!(e.contains("not valid"), "{e}");
        assert!(s.remove_choice("whisper", "tiny", &["ggml-tiny.bin"]).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[ broken", "the file is left as it was");
    }

    /// NIT 12 of the first security review: a known.json that cannot be read is never taken as empty and written over.
    #[test]
    fn a_known_file_that_cannot_be_read_is_refused_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::new(dir.path().join("speech"), ModelsLink::at(&dir.path().join("models")));
        s.remember("https://x/a", Known { sha256: "aa".into(), size: 2 }).unwrap();
        let path = dir.path().join("speech/known.json");
        std::fs::write(&path, "{ not json").unwrap();
        let e = s.known("https://x/a").unwrap_err();
        assert!(e.contains("known.json") && e.contains("not valid"), "{e}");
        assert!(s.remember("https://x/b", Known { sha256: "cc".into(), size: 2 }).unwrap_err().contains("known.json"));
        assert!(s.forget("https://x/a").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json", "the file is left as it was");
    }

    #[test]
    fn a_root_others_can_write_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("speech");
        std::fs::create_dir(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o777)).unwrap(); // not a program
        assert!(Store::new(root, ModelsLink::default()).ensure_root().unwrap_err().contains("written by others"));
    }
}
