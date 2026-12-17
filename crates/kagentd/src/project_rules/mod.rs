//! A provider rule per project (routes.md section 12): `settings.projectRules`, a protected section the owner sets on the screen. The
//! daemon installs the rules into the providers (the one check before a request is sent) and into the agent (the checks before a
//! subagent, a coder or a workflow worker starts).

pub mod http;
pub mod outside;
pub mod view;

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use kagent_providers::project_rule::{allows_coder, find, rule_words, Applied, ProjectRule};
use kagent_providers::store::valid_name;
use kagent_providers::ProviderStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sections::SectionError;
use crate::settings::Settings;

pub const KEY: &str = "projectRules";
const MAX_RULES: usize = 100;
const MAX_PROVIDERS: usize = 32;
const MAX_CODERS: usize = 16;
const MAX_SENDS_TO: usize = 200;

/// `settings.projectRules`: the rules by canonical folder.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectRulesSection {
    pub rules: BTreeMap<String, ProjectRule>,
}

impl ProjectRulesSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: KEY.into(), message };
        if self.rules.len() > MAX_RULES {
            return Err(bad(format!("at most {MAX_RULES} rules")));
        }
        for (folder, rule) in &self.rules {
            if !folder.starts_with('/') || folder.split('/').any(|c| c == "." || c == "..") {
                return Err(bad(format!("'{folder}' is not an absolute folder without . or ..")));
            }
            if rule.providers.len() > MAX_PROVIDERS {
                return Err(bad(format!("{folder}: at most {MAX_PROVIDERS} providers")));
            }
            for p in &rule.providers {
                let (pid, credential) = kagent_providers::split_account(p);
                if pid.is_empty() || pid.contains("::") || credential.is_some_and(|c| !valid_name(c)) {
                    return Err(bad(format!("{folder}: '{p}' is not a provider id or <providerId>#<credential>")));
                }
            }
            if rule.coders.len() > MAX_CODERS {
                return Err(bad(format!("{folder}: at most {MAX_CODERS} coder profiles")));
            }
            for (i, c) in rule.coders.iter().enumerate() {
                if c.profile.trim().is_empty() || c.profile.chars().count() > 64 {
                    return Err(bad(format!("{folder}: a coder profile is 1 to 64 characters")));
                }
                let n = c.sends_to.trim().chars().count();
                if n == 0 || n > MAX_SENDS_TO {
                    return Err(bad(format!("{folder}: coder {}: say where it sends this project (1 to {MAX_SENDS_TO} characters)", c.profile)));
                }
                if rule.coders[..i].iter().any(|o| o.profile == c.profile) {
                    return Err(bad(format!("{folder}: coder {} is there twice", c.profile)));
                }
            }
        }
        Ok(())
    }
}

/// The folders a patch names in `projectRules.rules`, made canonical (routes.md section 12.2): a symlink or `..` is saved as the folder
/// it is. A folder that does not exist is refused; `null` (remove) keeps the key as written.
pub fn canonical_patch(patch: &mut Value) -> Result<(), String> {
    let Some(rules) = patch.get_mut(KEY).and_then(|r| r.get_mut("rules")).and_then(Value::as_object_mut) else { return Ok(()) };
    let mut out = serde_json::Map::new();
    for (folder, rule) in std::mem::take(rules) {
        let key = if rule.is_null() {
            folder
        } else {
            let canonical = std::fs::canonicalize(folder.trim()).ok().filter(|p| p.is_dir() && folder.trim().starts_with('/')).ok_or_else(|| format!("invalid settings: projectRules: '{folder}' is not a folder"))?;
            canonical.to_string_lossy().to_string()
        };
        out.insert(key, rule);
    }
    *rules = out;
    Ok(())
}

/// The rules as the settings hold them now, or why they cannot be read.
pub fn rules_of(settings: &Settings) -> Result<BTreeMap<String, ProjectRule>, String> {
    settings.section::<ProjectRulesSection>(KEY).map(|s| s.rules).map_err(|e| e.to_string())
}

/// The rule that applies to `folder` now.
pub fn applied(settings: &RwLock<Settings>, folder: &str) -> Result<Option<Applied>, String> {
    let rules = rules_of(&settings.read().unwrap())?;
    Ok(find(&rules, folder))
}

/// Install the rules into the providers: every request of a project is checked against them before it is sent.
pub fn install(providers: &ProviderStore, settings: Arc<RwLock<Settings>>) {
    providers.set_rule_source(Arc::new(move |folder| applied(&settings, folder)));
}

/// The ruled folders and the sessions' folder, for the decisions of routes.md section 12.12 (content whose project is told by its
/// session, or cannot be told).
pub fn install_content(content: &kagent_core::content_rule::ContentRules, settings: Arc<RwLock<Settings>>, config: std::path::PathBuf, data: std::path::PathBuf) {
    content.set_dirs(config, data);
    content.set_ruled(Arc::new(move || ruled_folders(&settings.read().unwrap())));
}

/// The folders whose rule restricts anything, or why the rules cannot be read.
pub fn ruled_folders(settings: &Settings) -> Result<Vec<String>, String> {
    Ok(rules_of(settings)?.into_iter().filter(|(_, r)| r.mode != kagent_providers::project_rule::RuleMode::Any).map(|(f, _)| f).collect())
}

/// The rules as the core asks them (`kagent_core::agent::project_rules`).
pub struct Policy {
    pub settings: Arc<RwLock<Settings>>,
    pub providers: Arc<ProviderStore>,
}

impl kagent_core::agent::project_rules::ProjectRules for Policy {
    fn model(&self, project: &str, model_ref: &str) -> Option<String> {
        let model = if model_ref.trim().is_empty() { self.settings.read().unwrap().chat_model.clone() } else { model_ref.trim().to_string() };
        if model.is_empty() {
            return None;
        }
        self.providers.project_refusal(project, &model)
    }

    fn coder(&self, project: &str, profile: &str) -> Option<String> {
        coder_refusal(&self.settings, &self.providers, project, profile)
    }

    fn restricts(&self, project: &str) -> Option<String> {
        match applied(&self.settings, project) {
            Ok(Some(a)) if a.restricts() => Some(format!("project {} {}", a.name(), rule_words(&a, &self.providers))),
            Ok(_) => None,
            Err(e) => Some(format!("the project rules, which cannot be read ({e})")),
        }
    }
}

/// Why coder profile `profile` must not start in `project` (routes.md section 12.1): its tool talks to its own provider, so only an
/// explicit allow in the rule lets it.
pub fn coder_refusal(settings: &RwLock<Settings>, providers: &ProviderStore, project: &str, profile: &str) -> Option<String> {
    match applied(settings, project) {
        Ok(Some(a)) if !allows_coder(&a.rule, profile) => Some(format!(
            "not started: project {} {}; the coding agent {profile} talks to its own provider and the rule does not allow it",
            a.name(),
            rule_words(&a, providers)
        )),
        Ok(_) => None,
        Err(e) => Some(format!("not started: the project rules cannot be read ({e}); nothing of a project is sent until they can")),
    }
}

#[cfg(test)]
pub(crate) mod doors;
#[cfg(test)]
mod doors_runs;
#[cfg(test)]
mod doors_sessions;
#[cfg(test)]
mod doors_skills;
#[cfg(test)]
mod doors_tickets;
#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
pub(crate) mod tests;
