//! `<data>/code-graph.json` (mcp-client.md section 10.5): the projects the owner allowed to be indexed, and the fingerprint of each at
//! its last build or update, so a restart does not update an unchanged project. Never in the project. 0600, written atomically.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Approved {
    pub approved_at: String,
    /// The walk's fingerprint after the last build or update (`walk::Scan::fingerprint`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct File {
    #[serde(default)]
    projects: BTreeMap<String, Approved>,
}

pub struct Store {
    path: PathBuf,
    file: Mutex<File>,
}

impl Store {
    /// A file that does not parse is read as empty (every project asks again) and is not overwritten until the next approval.
    pub fn load(path: PathBuf) -> Self {
        let file = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { path, file: Mutex::new(file) }
    }

    pub fn get(&self, folder: &str) -> Option<Approved> {
        self.file.lock().unwrap().projects.get(folder).cloned()
    }

    pub fn all(&self) -> BTreeMap<String, Approved> {
        self.file.lock().unwrap().projects.clone()
    }

    pub fn approve(&self, folder: &str) {
        self.edit(|f| {
            f.projects.entry(folder.to_string()).or_insert_with(|| Approved { approved_at: chrono::Utc::now().to_rfc3339(), fingerprint: None });
        });
    }

    pub fn set_fingerprint(&self, folder: &str, fingerprint: u64) {
        self.edit(|f| {
            if let Some(a) = f.projects.get_mut(folder) {
                a.fingerprint = Some(fingerprint);
            }
        });
    }

    fn edit(&self, change: impl FnOnce(&mut File)) {
        let mut file = self.file.lock().unwrap();
        change(&mut file);
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let bytes = serde_json::to_vec_pretty(&*file).unwrap_or_default();
        if let Err(e) = kagent_core::atomic::write_with(&self.path, &bytes, kagent_core::atomic::Options::PRIVATE) {
            tracing::warn!("code-graph.json not saved: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_approval_is_remembered_across_a_load_with_its_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data/code-graph.json");
        let s = Store::load(path.clone());
        assert_eq!(s.get("/w/a"), None);
        s.approve("/w/a");
        s.set_fingerprint("/w/a", 7);
        s.set_fingerprint("/w/other", 9);
        let again = Store::load(path.clone());
        assert_eq!(again.get("/w/a").unwrap().fingerprint, Some(7));
        assert_eq!(again.get("/w/other"), None, "a fingerprint alone approves nothing");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
