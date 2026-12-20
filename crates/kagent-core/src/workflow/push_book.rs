//! The last pushed address of each project (workflows.md section 30.6), kept in KAgent's data folder (`<data>/push-addresses.json`), never
//! in a project: the card says "first push to this address" or "the address differs from the last push of this project", so a remote that
//! was pointed elsewhere before a run started (and so recorded as it was) still stands out.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The card's words for the first push of a project to an address.
pub const FIRST: &str = "first push to this address";
/// The card's words when the address is not the one this project pushed to last.
pub const DIFFERS: &str = "the address differs from the last push of this project";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Last {
    pub url_hash: String,
    pub host: String,
    pub path: String,
}

/// The file of the last addresses, by project folder.
pub struct PushBook {
    file: PathBuf,
}

impl PushBook {
    /// The book next to the runs folder (`<data>/runs` -> `<data>/push-addresses.json`).
    pub fn beside(runs: &Path) -> Self {
        let data = runs.parent().unwrap_or(runs);
        Self { file: data.join("push-addresses.json") }
    }

    fn all(&self) -> BTreeMap<String, Last> {
        std::fs::read(&self.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// The card's note for a push of `project` to the address `url_hash`: empty when it is the one pushed to last.
    pub fn note(&self, project: &str, url_hash: &str) -> &'static str {
        match self.all().get(project) {
            None => FIRST,
            Some(last) if last.url_hash == url_hash => "",
            Some(_) => DIFFERS,
        }
    }

    /// After a push: this project's last address.
    pub fn pushed(&self, project: &str, last: Last) {
        let mut all = self.all();
        all.insert(project.to_string(), last);
        let text = serde_json::to_vec_pretty(&all).unwrap_or_default();
        if let Err(e) = crate::atomic::write(&self.file, &text) {
            tracing::warn!("the last pushed address could not be kept: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_push_the_same_address_and_another_one() {
        let d = tempfile::tempdir().unwrap();
        let book = PushBook::beside(&d.path().join("runs"));
        assert_eq!(book.note("/p", "h1"), FIRST);
        book.pushed("/p", Last { url_hash: "h1".into(), host: "github.com".into(), path: "o/r.git".into() });
        assert_eq!(book.note("/p", "h1"), "");
        assert_eq!(book.note("/p", "h2"), DIFFERS);
        assert_eq!(book.note("/q", "h1"), FIRST, "each project has its own");
        assert!(d.path().join("push-addresses.json").is_file(), "kept in the data folder, beside the runs");
    }
}
