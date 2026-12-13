//! The registry of the projects the owner added (sidebar.md section 12, config.md section 30): `<config>/projects.json`, 0600,
//! changed only by the owner's routes (`http.rs`) and by the adoption on the first start (`adopt`). The file is protected like
//! `providers.json` (`protect.rs`): the agent's tools cannot write or read it, and no key of the `settings` tool names it.
//! Removing an entry changes nothing else: sessions, tickets and memories keep their folder path.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

pub mod http;

pub const FILE: &str = "projects.json";
/// The longest name of a project.
pub const NAME_CHARS: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub path: String,
    pub name: String,
    pub added_at: String,
    pub hidden: bool,
    pub coder_profile: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectsFile {
    pub projects: Vec<Entry>,
}

/// Why a change was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The name or the path is not acceptable (400).
    Invalid(String),
    /// The path or the name is already in the file (409).
    Taken(String),
    /// No project of that name (404).
    Unknown(String),
    /// The file cannot be read or written (500); a file that cannot be read is never overwritten.
    Failed(String),
}

pub struct Registry {
    path: PathBuf,
    /// Serializes every change and the read before it.
    lock: Mutex<()>,
}

/// The name a folder suggests: its last component.
pub fn folder_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string())
}

/// A name the owner gave: trimmed, 1 to `NAME_CHARS` characters, no control characters.
pub fn clean_name(name: &str) -> Result<String, Refused> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_CHARS || name.chars().any(char::is_control) {
        return Err(Refused::Invalid(format!("the name must be 1 to {NAME_CHARS} characters without control characters")));
    }
    Ok(name.to_string())
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Registry {
    /// The registry in `<config>`; nothing is read or written yet.
    pub fn open(config: &Path) -> Self {
        Self { path: config.join(FILE), lock: Mutex::new(()) }
    }

    /// Whether the file exists: no file is the first start with this build.
    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    fn read(&self) -> Result<ProjectsFile, Refused> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| Refused::Failed(format!("{} cannot be read: {e}", self.path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ProjectsFile::default()),
            Err(e) => Err(Refused::Failed(format!("{} cannot be read: {e}", self.path.display()))),
        }
    }

    fn write(&self, file: &ProjectsFile) -> Result<(), Refused> {
        let failed = |e: &dyn std::fmt::Display| Refused::Failed(format!("{} not written: {e}", self.path.display()));
        let json = serde_json::to_vec_pretty(file).map_err(|e| failed(&e))?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| failed(&e))?;
        }
        kagent_core::atomic::write_with(&self.path, &json, kagent_core::atomic::Options::PRIVATE).map_err(|e| failed(&e))
    }

    /// The added projects, in file order.
    pub fn list(&self) -> Result<Vec<Entry>, Refused> {
        let _guard = self.lock.lock().unwrap();
        Ok(self.read()?.projects)
    }

    /// Add the folder `path` (already checked and canonical). `name` defaults to the folder's name.
    pub fn add(&self, path: &str, name: Option<&str>) -> Result<Entry, Refused> {
        let name = match name.map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) => clean_name(n)?,
            None => clean_name(&folder_name(path))?,
        };
        let _guard = self.lock.lock().unwrap();
        let mut file = self.read()?;
        if file.projects.iter().any(|p| p.path == path) {
            return Err(Refused::Taken(format!("{path} is already added")));
        }
        if file.projects.iter().any(|p| same_name(&p.name, &name)) {
            return Err(Refused::Taken(format!("the name {name} is taken")));
        }
        let entry = Entry { path: path.into(), name, added_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true), hidden: false, coder_profile: String::new(), note: String::new() };
        file.projects.push(entry.clone());
        self.write(&file)?;
        Ok(entry)
    }

    /// Remove the entry called `name` from the file. Nothing else is touched.
    pub fn remove(&self, name: &str) -> Result<Entry, Refused> {
        let _guard = self.lock.lock().unwrap();
        let mut file = self.read()?;
        let i = file.projects.iter().position(|p| same_name(&p.name, name)).ok_or_else(|| Refused::Unknown(format!("no project called {name}")))?;
        let entry = file.projects.remove(i);
        self.write(&file)?;
        Ok(entry)
    }
}

#[cfg(test)]
mod tests;
