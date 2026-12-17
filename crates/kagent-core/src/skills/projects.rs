//! The project a skill was written in (skills.md section 13): `skill_save` records the project of the turn that saves it, and a
//! skill whose project has a rule other than `any` is given only to turns that rule allows (routes.md section 12.11). The record
//! lives in `<config>/skill-projects.json`, a protected file the agent's file tools and shell cannot change without a card; only the
//! owner clears an entry (`DELETE /api/skills/:name/project`). Only skills of the owner's root carry one.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::content_rule::{ContentRules, TurnScope};

use super::library::{SkillEntry, SkillSource};

/// `{"<skill name>": "<project folder>"}`. Read again on every question, so a change on disk is seen at once.
#[derive(Debug, Default)]
pub struct SkillProjects {
    /// `None`: kept in memory only (tests).
    path: Option<PathBuf>,
    memory: Mutex<BTreeMap<String, String>>,
}

impl SkillProjects {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: Some(path.into()), memory: Default::default() }
    }

    /// Every record, or why the file cannot be read (then nothing of a user skill is given to a turn, and nothing is written).
    fn read(&self) -> Result<BTreeMap<String, String>, String> {
        let Some(path) = &self.path else { return Ok(self.memory.lock().unwrap().clone()) };
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{} cannot be read: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(e) => Err(format!("{} cannot be read: {e}", path.display())),
        }
    }

    /// The project of the skill `name`, none, or why the record cannot be read.
    pub fn project(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.read()?.get(name).cloned())
    }

    /// Record `project` for `name` (none: the entry goes). Refused while the file cannot be read: writing it again would drop the
    /// projects of the other skills.
    pub fn set(&self, name: &str, project: Option<&str>) -> Result<(), String> {
        let mut all = self.read()?;
        let changed = match project.map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => all.insert(name.to_string(), p.to_string()).as_deref() != Some(p),
            None => all.remove(name).is_some(),
        };
        if !changed {
            return Ok(());
        }
        match &self.path {
            None => {
                *self.memory.lock().unwrap() = all;
                Ok(())
            }
            Some(path) => {
                let json = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                crate::atomic::write_with(path, &json, crate::atomic::Options::PRIVATE).map_err(|e| format!("{} not written: {e}", path.display()))
            }
        }
    }
}

/// The skills under the project rules: the shared decision and the record of each skill's project.
#[derive(Clone)]
pub struct SkillGuard {
    pub rules: Arc<ContentRules>,
    pub projects: Arc<SkillProjects>,
}

impl SkillGuard {
    /// The project `entry` carries: only a skill of the owner's root has one.
    pub fn project_of(&self, entry: &SkillEntry) -> Result<Option<String>, String> {
        if entry.source != SkillSource::User {
            return Ok(None);
        }
        self.projects.project(&entry.name)
    }

    /// Whether `entry` may be given to a turn of `scope` (routes.md section 12.11). A record that cannot be read gives no user
    /// skill to any turn (fail closed).
    pub fn allows(&self, entry: &SkillEntry, scope: Option<&TurnScope>) -> bool {
        match self.project_of(entry) {
            Ok(project) => self.rules.may_receive(scope, project.as_deref()),
            Err(_) => false,
        }
    }

    /// `allows` for a tool call of `session_id`.
    pub fn allows_in(&self, entry: &SkillEntry, session_id: &str) -> bool {
        self.allows(entry, self.rules.scope_for_call(session_id).as_ref())
    }
}

/// The project of the turn running now (`CALL_PROJECT`), made canonical as the rules are.
pub fn turn_project() -> Option<String> {
    crate::model::current_project().map(|p| crate::content_rule::canonical(&p).to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_round_trips_and_a_damaged_file_refuses_to_be_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let store = SkillProjects::at(dir.path().join("skill-projects.json"));
        assert_eq!(store.project("a"), Ok(None), "no file: no records");
        store.set("a", Some("/w/acme")).unwrap();
        store.set("b", Some("/w/beta")).unwrap();
        store.set("b", None).unwrap();
        assert_eq!(store.project("a"), Ok(Some("/w/acme".into())));
        assert_eq!(store.project("b"), Ok(None));
        std::fs::write(dir.path().join("skill-projects.json"), "{ damaged").unwrap();
        assert!(store.project("a").is_err());
        assert!(store.set("c", Some("/w/acme")).is_err(), "never writes over what it cannot read");
        assert_eq!(std::fs::read_to_string(dir.path().join("skill-projects.json")).unwrap(), "{ damaged");
    }
}
