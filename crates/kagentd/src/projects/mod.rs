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

    /// Set `hidden` of the entry called `name`; nothing else changes.
    pub fn set_hidden(&self, name: &str, hidden: bool) -> Result<Entry, Refused> {
        let _guard = self.lock.lock().unwrap();
        let mut file = self.read()?;
        let entry = file.projects.iter_mut().find(|p| same_name(&p.name, name)).ok_or_else(|| Refused::Unknown(format!("no project called {name}")))?;
        entry.hidden = hidden;
        let entry = entry.clone();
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

    /// The first start with this build (no file yet): every folder in `folders` (the folders of the sessions and of the tickets)
    /// that is a directory is added, with a name no other entry has, and the file is written (empty when there is none). With the file
    /// present nothing changes, so a project the owner removed stays removed. Returns the entries added.
    pub fn adopt(&self, folders: &[String]) -> Result<Vec<Entry>, Refused> {
        let _guard = self.lock.lock().unwrap();
        if self.path.exists() {
            return Ok(Vec::new());
        }
        let mut file = ProjectsFile::default();
        let mut added = Vec::new();
        let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        for folder in folders {
            if !Path::new(folder).is_dir() || file.projects.iter().any(|p| &p.path == folder) {
                continue;
            }
            let base = clean_name(&folder_name(folder)).unwrap_or_else(|_| "project".into());
            let mut name = base.clone();
            let mut n = 2;
            while file.projects.iter().any(|p| same_name(&p.name, &name)) {
                name = format!("{base}-{n}");
                n += 1;
            }
            let entry = Entry { path: folder.clone(), name, added_at: at.clone(), hidden: false, coder_profile: String::new(), note: String::new() };
            file.projects.push(entry.clone());
            added.push(entry);
        }
        self.write(&file)?;
        Ok(added)
    }
}

/// The folders of every session (archived and subagent ones too) and of every project of the tickets, once each, in the order found.
pub async fn existing_folders(sessions: &kagent_core::session::SessionStore, tickets: &crate::tickets::Tickets) -> Vec<String> {
    let mut folders: Vec<String> = Vec::new();
    for meta in sessions.list().await.unwrap_or_default() {
        folders.extend(meta.project);
    }
    folders.extend(tickets.list(&Default::default()).projects.into_iter().filter_map(|p| p.path));
    let mut seen = std::collections::HashSet::new();
    folders.retain(|f| seen.insert(f.clone()));
    folders
}

/// The adoption of the first start; a failure is logged and the daemon starts anyway (the next start tries again, the file being absent).
pub async fn adopt_existing(registry: &Registry, agent: &std::sync::Arc<kagent_core::agent::Agent>, tickets: &crate::tickets::Tickets) {
    if registry.exists() {
        return;
    }
    let folders = existing_folders(agent.store(), tickets).await;
    match registry.adopt(&folders) {
        Ok(added) => tracing::info!("projects.json created with {} projects from the folders of sessions and tickets", added.len()),
        Err(e) => tracing::warn!("projects.json not created: {e:?}"),
    }
}

#[cfg(test)]
mod tests;
