//! The folder a phone gives to work in (remote.md section 9.2 B): one the owner has among his projects needs nothing, any other needs a
//! Step-up. SECURITY: a folder brings its own instructions into the prompt, decides what a coder and full control may touch without a card,
//! and which provider rule holds. The handler asks here, with the path it is going to store: the class of the route cannot know it.

use std::path::{Path, PathBuf};

use kagent_core::audit::remote;
use kagent_core::tools::xdg;

use crate::remote::door::step_up_required;
use crate::server::HttpError;
use crate::AppState;

/// The folders that are the owner's projects now: what he added, and what is under his project roots.
pub struct Folders(Vec<PathBuf>);

impl Folders {
    /// `None` when nothing is to be asked: the machine itself, or a phone's request with a checked Step-up.
    pub async fn of(st: &AppState) -> Option<Self> {
        if !remote::unsigned() {
            return None;
        }
        // A registry that cannot be read knows no folder.
        let mut known: Vec<PathBuf> = st.projects.list().unwrap_or_default().into_iter().map(|p| PathBuf::from(p.path)).collect();
        let roots = st.settings.read().unwrap().desktop_prefs().project_roots;
        known.extend(tokio::task::spawn_blocking(move || xdg::projects(&roots)).await.unwrap_or_default());
        Some(Self::new(known))
    }

    fn new(known: Vec<PathBuf>) -> Self {
        Self(known.into_iter().filter_map(|p| std::fs::canonicalize(p).ok()).collect())
    }

    /// Whether `folder` (canonical) is one of the projects, or in one.
    fn hold(&self, folder: &Path) -> bool {
        self.0.iter().any(|known| folder.starts_with(known))
    }
}

/// Whether work may go to `folder` (canonical; `None`: to no folder) from `leaves`, the rule of the project it is in now: a conversation that
/// leaves a project with a provider rule takes its content out of the rule.
pub fn may_go(folders: Option<&Folders>, folder: Option<&Path>, leaves: Option<String>) -> Result<(), HttpError> {
    match folders {
        Some(known) if leaves.is_some() || folder.is_some_and(|f| !known.hold(f)) => Err(step_up_required()),
        _ => Ok(()),
    }
}

/// A run or a comparison in the folder that `body` names under `project`. The checks of the folder itself are the handler's, after this.
pub async fn may_run_in(st: &AppState, body: &serde_json::Value) -> Result<(), HttpError> {
    let Some(folders) = Folders::of(st).await else { return Ok(()) };
    let Some(project) = body.get("project").and_then(serde_json::Value::as_str) else { return Ok(()) };
    may_go(Some(&folders), Some(&super::check(project).await?), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_of_the_owner_and_what_is_in_it_need_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| {
            let p = dir.path().join(name);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::canonicalize(p).unwrap()
        };
        let (mine, inner, other, longer) = (at("mine"), at("mine/web"), at("other"), at("mine2"));
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&mine, &link).unwrap();
        for known in [Folders::new(vec![mine.clone()]), Folders::new(vec![link, dir.path().join("gone")])] {
            for good in [Some(mine.as_path()), Some(inner.as_path()), None] {
                assert!(may_go(Some(&known), good, None).is_ok(), "{good:?}");
            }
            for odd in [&other, &longer, &std::fs::canonicalize(dir.path()).unwrap(), Path::new("/")] {
                assert_eq!(may_go(Some(&known), Some(odd), None).unwrap_err().1, "step_up_required", "{odd:?}");
            }
            assert_eq!(may_go(Some(&known), None, Some("a rule".into())).unwrap_err().1, "step_up_required", "it leaves the rule");
        }
        assert!(may_go(None, Some(&other), Some("a rule".into())).is_ok(), "the window, or a signed request");
        assert!(may_go(Some(&Folders::new(Vec::new())), Some(&mine), None).is_err(), "no project is known");
    }
}
