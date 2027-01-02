//! The daemon's skills library: one copy behind a lock, read for the prompt of every
//! turn, by `load_skill` and by the skills API, read again when a skill changed.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use kagent_core::agent::TurnOpts;
use kagent_core::protocol::AgentEvent;
use kagent_core::session::context_off::ContextOff;
use kagent_core::content_rule::{ContentRules, TurnScope};
use kagent_core::skills::{frontmatter, LoadSkill, SkillCounter, SkillEntry, SkillGuard, SkillLibrary, SkillProjects, SkillRoot, SkillSource, tool::expand_dirs};
use kagent_core::tool::Tool;
use serde::Serialize;
use tokio::sync::broadcast;

use crate::sections::SkillsSection;
use crate::skills_sources::{ImportedFrom, SourceStore};

/// A skill the library holds, as an import or a source checks against it: its name,
/// where it comes from, and its folder with every link resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub name: String,
    pub source: SkillSource,
    pub real_dir: PathBuf,
}

#[derive(Clone)]
pub struct SkillHub {
    library: Arc<RwLock<SkillLibrary>>,
    events: broadcast::Sender<AgentEvent>,
    counter: Arc<SkillCounter>,
    /// The store of skill sources: it says where an imported skill came from.
    sources: Option<Arc<SourceStore>>,
    /// The project a skill was written in, under the project rules (skills.md section 13). The daemon always sets it.
    guard: Option<SkillGuard>,
}

/// One skill as the API shows it (api.md section 6).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillView {
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub when_to_use: String,
    pub source: SkillSource,
    /// The skill's folder as found; `real_path` is it with every link resolved.
    pub path: PathBuf,
    pub real_path: PathBuf,
    pub enabled: bool,
    pub shadowed: bool,
    pub size_bytes: u64,
    /// Only where the API sends it (`GET /api/skills/:name`, a write): as stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    pub uses: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub last_used: String,
    pub symlink: bool,
    /// When `SKILL.md` was last written, RFC 3339; empty when unknown.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub updated_at: String,
    /// An imported skill: where it came from, when KAgent recorded it (S21).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported_from: Option<ImportedFrom>,
    /// The project folder of the turn that wrote it (skills.md section 13); absent when none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

impl SkillHub {
    /// Scan every root once. `roots` in any order. Uses are counted in `usage_path`.
    pub fn new(roots: &[SkillRoot], disabled: &[String], events: broadcast::Sender<AgentEvent>, usage_path: impl Into<PathBuf>) -> Self {
        let library = SkillLibrary::scan(roots, disabled);
        tracing::info!(
            "skills: {} enabled of {} found, roots {:?}",
            library.available_count(),
            library.all().count(),
            library.roots().iter().map(|r| r.path.display().to_string()).collect::<Vec<_>>()
        );
        Self { library: Arc::new(RwLock::new(library)), events, counter: Arc::new(SkillCounter::load(usage_path)), sources: None, guard: None }
    }

    /// Under the project rules (routes.md section 12.11): `projects` records the project of each skill the agent writes.
    pub fn with_guard(mut self, rules: Arc<ContentRules>, projects: Arc<SkillProjects>) -> Self {
        self.guard = Some(SkillGuard { rules, projects });
        self
    }

    /// Whether `entry` may be given to a turn of `scope`.
    fn allows(&self, entry: &SkillEntry, scope: Option<&TurnScope>) -> bool {
        self.guard.as_ref().is_none_or(|g| g.allows(entry, scope))
    }

    /// With the store of skill sources: an imported skill then says where it came from.
    pub fn with_sources(mut self, sources: Arc<SourceStore>) -> Self {
        self.sources = Some(sources);
        self
    }

    /// The text of a skill that is switched on, its folder and the project it carries, for a step of a flow (flows.md section 3.6). `None` too when the
    /// project cannot be read: nobody knows then where the skill may be used.
    pub fn for_a_flow(&self, name: &str) -> Option<kagent_core::workflow::flow::FlowSkill> {
        let library = self.library.read().unwrap();
        let entry = library.get(name).filter(|e| e.available())?;
        let project = match &self.guard {
            Some(guard) => guard.project_of(entry).ok()?,
            None => None,
        };
        Some(kagent_core::workflow::flow::FlowSkill { body: kagent_core::skills::expand_dirs(&entry.body, &entry.dir), dir: Some(entry.dir.clone()), project })
    }

    /// Every skill the library holds, the shadowed ones included: what "installed"
    /// and "name exists" mean for an import (skills.md sections 7 and 8).
    pub fn installed(&self) -> Vec<Installed> {
        self.library.read().unwrap().all().map(|e| Installed { name: e.name.clone(), source: e.source, real_dir: real_dir_of(&e.dir) }).collect()
    }

    /// The `load_skill` tool over this library.
    pub fn tool(&self) -> LoadSkill {
        let tool = LoadSkill::new(self.library.clone(), self.counter.clone());
        match &self.guard {
            Some(guard) => tool.with_guard(guard.clone()),
            None => tool,
        }
    }

    pub fn library(&self) -> &Arc<RwLock<SkillLibrary>> {
        &self.library
    }

    /// How often each skill was loaded: read by the API, written by `load_skill` and by
    /// a message that names a skill.
    pub fn counter(&self) -> &Arc<SkillCounter> {
        &self.counter
    }

    /// The folder of `source`, as the library scans it.
    pub fn root(&self, source: SkillSource) -> PathBuf {
        self.library.read().unwrap().roots().iter().find(|r| r.source == source).map(|r| r.path.clone()).unwrap_or_default()
    }

    /// First thing the config closure does (skills.md section 3): rescan when a skill
    /// was added, removed or edited, or `skills.disabled` changed, and tell the UI.
    pub fn refresh(&self, skills: &SkillsSection) -> bool {
        let mut library = self.library.write().unwrap();
        if !library.refresh_if_changed(&skills.disabled) {
            return false;
        }
        let count = library.available_count();
        tracing::info!("skills changed: {count} enabled");
        let _ = self.events.send(AgentEvent::SkillsChanged { count });
        true
    }

    /// The prompt index of a turn of `scope`, within `skills.indexBudgetChars`: a skill of a project whose rule refuses the turn's
    /// models is not named (skills.md section 13).
    pub fn index_for(&self, budget_chars: u32, scope: Option<&TurnScope>) -> String {
        self.index_without(budget_chars, scope, &ContextOff::default())
    }

    /// `index_for` of a conversation that leaves skills out (context.md section 10): they are not named, in either line.
    pub fn index_without(&self, budget_chars: u32, scope: Option<&TurnScope>, off: &ContextOff) -> String {
        self.library.read().unwrap().index_where(budget_chars as usize, &|e| !off.hides_skill(&e.name) && self.allows(e, scope))
    }

    /// The owner makes a skill general (`DELETE /api/skills/:name/project`): it no longer carries the project it was written in.
    /// `None`: no such skill.
    pub fn clear_project(&self, name: &str) -> Option<Result<SkillView, String>> {
        self.view(name, false)?;
        if let Some(guard) = &self.guard {
            if let Err(e) = guard.projects.set(name, None) {
                return Some(Err(e));
            }
        }
        let _ = self.events.send(AgentEvent::SkillsChanged { count: self.available_count() });
        self.view(name, false).map(Ok)
    }

    /// A skill the owner made, through the API or an import: it carries no project, whatever a stale record says.
    pub fn owners_own(&self, name: &str) {
        if let Some(guard) = &self.guard {
            if let Err(e) = guard.projects.set(name, None) {
                tracing::warn!("skill {name}: {e}");
            }
        }
    }

    /// Read every root again now, and tell the UI: after a skill was written or removed
    /// by `skill_save`, `skill_delete` or the API. Answers with the enabled count.
    pub fn reload(&self) -> usize {
        self.notifier()();
        self.available_count()
    }

    pub fn available_count(&self) -> usize {
        self.library.read().unwrap().available_count()
    }

    /// Every skill found, winners first (user, imported, bundled, each alphabetical),
    /// then those they hide. No bodies.
    pub fn views(&self) -> Vec<SkillView> {
        let library = self.library.read().unwrap();
        library.all().map(|e| self.view_of(e, false)).collect()
    }

    /// The skill that owns `name`, enabled or not; `None` for an unknown name.
    pub fn view(&self, name: &str, with_body: bool) -> Option<SkillView> {
        let library = self.library.read().unwrap();
        let found = library.all().find(|e| e.name == name).map(|e| self.view_of(e, with_body));
        found
    }

    fn view_of(&self, entry: &SkillEntry, with_body: bool) -> SkillView {
        let use_ = self.counter.get(&entry.name);
        let symlink = std::fs::symlink_metadata(&entry.dir).is_ok_and(|m| m.file_type().is_symlink());
        SkillView {
            real_path: real_dir_of(&entry.dir),
            // A skill of the owner never says it was imported, whatever a stale record names.
            imported_from: (entry.source == SkillSource::Imported).then(|| self.sources.as_ref()?.provenance(&entry.name)).flatten(),
            body: with_body.then(|| entry.body.clone()),
            uses: use_.as_ref().map(|u| u.uses).unwrap_or(0),
            last_used: use_.map(|u| u.last_used).unwrap_or_default(),
            updated_at: std::fs::metadata(&entry.path)
                .ok()
                .and_then(|m| m.modified().ok())
                .map(|t| DateTime::<Utc>::from(t).to_rfc3339())
                .unwrap_or_default(),
            symlink,
            project: self.guard.as_ref().and_then(|g| g.project_of(entry).ok().flatten()),
            name: entry.name.clone(),
            description: entry.description.clone(),
            when_to_use: entry.when_to_use.clone(),
            source: entry.source,
            path: entry.dir.clone(),
            enabled: entry.enabled,
            shadowed: entry.shadowed,
            size_bytes: entry.size_bytes,
        }
    }

    /// The skill a message names with `/<name>` (skills.md section 6): an enabled one
    /// only. Its name and its body with the directory variables expanded.
    pub fn named(&self, text: &str, scope: Option<&TurnScope>) -> Option<(String, String)> {
        let name = named_skill(text)?;
        let library = self.library.read().unwrap();
        let entry = library.get(name).filter(|e| e.available() && self.allows(e, scope))?;
        Some((entry.name.clone(), expand_dirs(&entry.body, &entry.dir)))
    }

    /// `turn_opts_in` without a turn's scope: only a skill free of a project's rule.
    #[cfg(test)]
    pub fn turn_opts(&self, text: &str) -> TurnOpts {
        self.turn_opts_in(text, None)
    }

    /// The prompt index of every available skill (tests: no turn).
    #[cfg(test)]
    pub fn index(&self, budget_chars: u32) -> String {
        self.library.read().unwrap().index(budget_chars as usize)
    }

    /// What the turn of that message needs: the skill's body as its prompt block, and
    /// one use counted. Any other message gets the defaults; so does a skill of a project
    /// whose rule refuses the turn of `scope` (sent as plain text, as an unknown one).
    pub fn turn_opts_in(&self, text: &str, scope: Option<&TurnScope>) -> TurnOpts {
        let Some((name, body)) = self.named(text, scope) else { return TurnOpts::default() };
        self.counter.record(&name);
        TurnOpts { system_suffix: Some(crate::prompt::skill_block(&name, &body)), ..Default::default() }
    }

    /// `skill_save` and `skill_delete` over the owner's root. After each write or
    /// removal the library is read again, so `load_skill` and the next prompt see it
    /// without waiting for the next turn.
    pub fn author_tools(&self) -> Vec<Arc<dyn Tool>> {
        let library = self.library.clone();
        let user_root = self.root(SkillSource::User);
        let mut save = kagent_core::skills::author::SkillSave::new(library.clone(), user_root.clone(), self.notifier());
        let mut delete = kagent_core::skills::author::SkillDelete::new(library, user_root, self.notifier());
        if let Some(guard) = &self.guard {
            save = save.with_guard(guard.clone());
            delete = delete.with_guard(guard.clone());
        }
        vec![Arc::new(save), Arc::new(delete)]
    }

    fn notifier(&self) -> kagent_core::skills::author::OnChange {
        let (library, events) = (self.library.clone(), self.events.clone());
        Arc::new(move || {
            let count = {
                let mut library = library.write().unwrap();
                library.reload();
                library.available_count()
            };
            tracing::info!("skills changed: {count} enabled");
            let _ = events.send(AgentEvent::SkillsChanged { count });
        })
    }
}

/// The folder with every link resolved; itself when it cannot be resolved.
fn real_dir_of(dir: &Path) -> PathBuf {
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
}

/// The skill a message names: the text starts with `/<name>` and the name ends at the
/// first whitespace. `None` for any other text, a `/<name>` that is not a valid name
/// included.
pub fn named_skill(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('/')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let name = &rest[..end];
    frontmatter::valid_name(name).then_some(name)
}


#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_incident;
#[cfg(test)]
mod tests_handover;
