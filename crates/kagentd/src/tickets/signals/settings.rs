//! `settings.issues` (tickets.md section 15, config.md section 31b): what an owner's edit of a ticket may lead to. Protected: the
//! `settings` tool cannot set it, so the agent cannot turn `do` on.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

/// `off`: nothing. `propose` (default): a proposal the owner accepts. `do`: the desk's plan at once, never a build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnChange {
    Off,
    #[default]
    Propose,
    Do,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct IssuesSection {
    pub on_change: OnChange,
    /// A project's folder to its own mode; it wins over `on_change`.
    pub projects: BTreeMap<String, OnChange>,
}

const MAX_PROJECTS: usize = 100;

impl IssuesSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| Err(SectionError::Invalid { key: "issues".into(), message });
        if self.projects.len() > MAX_PROJECTS {
            return bad(format!("projects holds at most {MAX_PROJECTS} folders, not {}", self.projects.len()));
        }
        if let Some(p) = self.projects.keys().find(|p| !p.starts_with('/')) {
            return bad(format!("projects: {p:?} is not an absolute folder"));
        }
        Ok(())
    }

    /// The mode for a ticket of `project` (`None`: the Inbox, which has no folder and so only the general mode). A folder is the same
    /// folder however it is written (`/a/`, `/a//`, `/b/../a`, a link to it): when two spellings of it carry different modes, or when in
    /// doubt, the stricter one holds (`off` over `propose` over `do`).
    pub fn mode(&self, project: Option<&str>) -> OnChange {
        let Some(project) = project else { return self.on_change };
        self.projects.iter().filter(|(k, _)| same_folder(k, project)).map(|(_, m)| *m).min().unwrap_or(self.on_change)
    }
}

/// Two spellings of one folder (`/a/`, `/b/../a`, a link to it).
pub(crate) fn same_folder(written: &str, project: &str) -> bool {
    clean(written) == clean(project) || real(written) == real(project)
}

/// `/a//b/./c/../d/` as `/a/b/d`, by the text alone.
fn clean(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in p.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    format!("/{}", parts.join("/"))
}

/// The folder as the disk knows it (links resolved) when it exists, else as cleaned.
fn real(p: &str) -> String {
    let c = clean(p);
    std::fs::canonicalize(&c).map(|r| r.to_string_lossy().to_string()).unwrap_or(c)
}

impl Settings {
    pub fn issues_config(&self) -> IssuesSection {
        self.section::<IssuesSection>("issues").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_default_proposes_and_do_is_never_on_unless_set() {
        let s = Settings::defaults();
        assert_eq!(s.issues_config().on_change, OnChange::Propose);
        assert_eq!(s.issues_config().mode(Some("/a")), OnChange::Propose);
    }

    #[test]
    fn a_project_wins_and_typos_and_relative_folders_fail() {
        let mut s = Settings::defaults();
        s.patch(json!({"issues": {"onChange": "off", "projects": {"/a": "do"}}})).unwrap();
        let c = s.issues_config();
        assert_eq!((c.mode(Some("/a")), c.mode(Some("/b")), c.mode(None)), (OnChange::Do, OnChange::Off, OnChange::Off));
        assert!(s.patch(json!({"issues": {"onchnage": "do"}})).is_err());
        assert!(s.patch(json!({"issues": {"projects": {"rel": "do"}}})).is_err());
        assert!(s.patch(json!({"issues": {"onChange": "always"}})).is_err());
    }

    #[test]
    fn an_off_holds_however_the_folder_is_written() {
        // The owner writes "/a/" and the ticket's project is "/a": the owner's off must not be ignored (the stricter mode holds).
        for written in ["/a/", "/a//", "/a/.", "/b/../a", "/a/./"] {
            let mut s = Settings::defaults();
            s.patch(json!({"issues": {"onChange": "do", "projects": {written: "off"}}})).unwrap();
            assert_eq!(s.issues_config().mode(Some("/a")), OnChange::Off, "{written}");
            assert_eq!(s.issues_config().mode(Some("/a/")), OnChange::Off, "{written}, the project written with a slash");
            assert_eq!(s.issues_config().mode(Some("/ab")), OnChange::Do, "{written} is not /ab");
        }
    }

    #[test]
    fn two_spellings_of_one_folder_take_the_stricter_mode() {
        let mut s = Settings::defaults();
        s.patch(json!({"issues": {"projects": {"/a": "do", "/a/": "off", "/c": "propose", "/c//": "do"}}})).unwrap();
        let c = s.issues_config();
        assert_eq!((c.mode(Some("/a")), c.mode(Some("/c"))), (OnChange::Off, OnChange::Propose));
    }
}
