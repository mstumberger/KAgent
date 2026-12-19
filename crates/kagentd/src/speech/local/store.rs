//! Where the local speech files live and what KAgent knows of them (local-speech.md section 5): `<data>/speech/` (0700, the user's,
//! not writable by others), `whisper/<file>` and `piper/<voice>/<file>`; `installed.json`, what Install put there per engine and choice;
//! `known.json`, the SHA-256 and size of the first download of each address (trust on first use), which Remove keeps.

use std::collections::BTreeMap;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::engines::plain_name;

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
    pub root: PathBuf,
}

impl Store {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Make `<data>/speech/` (0700) if it is not there, and check it: a folder, the user's, not writable by group or others.
    pub fn ensure_root(&self) -> Result<(), String> {
        if !self.root.exists() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.root).map_err(|e| format!("{} could not be made ({e})", self.root.display()))?;
            let _ = std::fs::set_permissions(&self.root, std::fs::Permissions::from_mode(0o700));
        }
        private_dir(&self.root)
    }

    /// The folder of a choice's files: `whisper/` for every model, `piper/<voice>/` for a voice.
    pub fn choice_dir(&self, engine: &str, choice: &str) -> Result<PathBuf, String> {
        plain_name(engine)?;
        plain_name(choice)?;
        Ok(if engine == "piper" { self.root.join("piper").join(choice) } else { self.root.join(engine) })
    }

    pub fn dest(&self, engine: &str, choice: &str, file: &str) -> Result<PathBuf, String> {
        plain_name(file)?;
        Ok(self.choice_dir(engine, choice)?.join(file))
    }

    /// Make the choice's folder (0700), under the checked root.
    pub fn make_choice_dir(&self, engine: &str, choice: &str) -> Result<PathBuf, String> {
        self.ensure_root()?;
        let dir = self.choice_dir(engine, choice)?;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(|e| format!("{} could not be made ({e})", dir.display()))?;
        private_dir(&dir)?;
        Ok(dir)
    }

    fn installed_path(&self) -> PathBuf {
        self.root.join("installed.json")
    }

    fn known_path(&self) -> PathBuf {
        self.root.join("known.json")
    }

    fn read_installed(&self) -> Installed {
        std::fs::read_to_string(self.installed_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn write_installed(&self, i: &Installed) -> Result<(), String> {
        self.ensure_root()?;
        kagent_core::atomic::write(&self.installed_path(), serde_json::to_string_pretty(i).unwrap_or_default().as_bytes()).map_err(|e| format!("installed.json could not be written ({e})"))
    }

    /// What Install put there, every choice.
    pub fn installed(&self) -> Vec<InstalledChoice> {
        self.read_installed().choices
    }

    /// The record of one choice, when it is complete and its files are still there with their sizes.
    pub fn complete(&self, engine: &str, choice: &str, names: &[&str]) -> Option<InstalledChoice> {
        let c = self.installed().into_iter().find(|c| c.engine == engine && c.choice == choice)?;
        let all = names.iter().all(|n| c.files.iter().any(|f| f.name == *n && self.dest(engine, choice, n).ok().and_then(|p| std::fs::symlink_metadata(p).ok()).is_some_and(|m| m.is_file() && m.len() == f.size)));
        all.then_some(c)
    }

    /// Add one finished file to the record of its choice.
    pub fn add_file(&self, engine: &str, choice: &str, file: InstalledFile) -> Result<(), String> {
        let mut i = self.read_installed();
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
        let mut i = self.read_installed();
        let recorded: Vec<String> = i.choices.iter().filter(|c| c.engine == engine && c.choice == choice).flat_map(|c| c.files.iter().map(|f| f.name.clone())).collect();
        let mut doomed = Vec::new();
        for name in &recorded {
            doomed.push(self.dest(engine, choice, name)?);
        }
        for name in recorded.iter().map(String::as_str).chain(parts.iter().copied()) {
            doomed.push(crate::local_models::download::part_path(&self.dest(engine, choice, name)?.to_string_lossy()));
        }
        let mut freed = 0;
        for p in &doomed {
            if let Ok(m) = std::fs::symlink_metadata(p) {
                if !m.is_file() {
                    continue;
                }
                std::fs::remove_file(p).map_err(|e| format!("{} could not be deleted ({e})", p.display()))?;
                freed += m.len();
            }
        }
        i.choices.retain(|c| !(c.engine == engine && c.choice == choice));
        i.schema_version = 1;
        self.write_installed(&i)?;
        let dir = self.choice_dir(engine, choice)?;
        if dir.exists() && std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none()) {
            let _ = std::fs::remove_dir(&dir);
        }
        Ok(freed)
    }

    /// The hash and size recorded for an address, if it was downloaded before.
    pub fn known(&self, url: &str) -> Option<Known> {
        let k: KnownFile = std::fs::read_to_string(self.known_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        k.files.get(url).cloned()
    }

    /// Record the first download of an address. A second record of another hash is refused (it never replaces the first).
    pub fn remember(&self, url: &str, known: Known) -> Result<(), String> {
        self.ensure_root()?;
        let mut k: KnownFile = std::fs::read_to_string(self.known_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if let Some(old) = k.files.get(url) {
            return if old.sha256 == known.sha256 { Ok(()) } else { Err("the file differs from the one downloaded before".into()) };
        }
        k.schema_version = 1;
        k.files.insert(url.to_string(), known);
        kagent_core::atomic::write(&self.known_path(), serde_json::to_string_pretty(&k).unwrap_or_default().as_bytes()).map_err(|e| format!("known.json could not be written ({e})"))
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
        let s = Store::new(dir.path().join("speech"));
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
        assert!(s.installed().is_empty());
        assert!(s.dest("piper", "../x", "a").is_err() && s.dest("whisper", "base", "../../x").is_err());
    }

    #[test]
    fn the_first_hash_of_an_address_is_kept_and_another_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::new(dir.path().join("speech"));
        assert!(s.known("https://x/a").is_none());
        s.remember("https://x/a", Known { sha256: "aa".into(), size: 2 }).unwrap();
        s.remember("https://x/a", Known { sha256: "aa".into(), size: 2 }).unwrap();
        assert!(s.remember("https://x/a", Known { sha256: "bb".into(), size: 2 }).is_err());
        assert_eq!(s.known("https://x/a").unwrap().sha256, "aa");
    }

    #[test]
    fn a_root_others_can_write_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("speech");
        std::fs::create_dir(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(Store::new(root).ensure_root().unwrap_err().contains("written by others"));
    }
}
