//! A provider rule per project (routes.md section 12): which providers may receive the content of a project. The rule is the
//! owner's (a protected setting the daemon reads); this module holds its shape, which rule applies to a folder, and the one check of
//! a resolved model against it. The provider client calls the check before a request is built, so a refused provider is never sent
//! anything.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::config::ProviderEntry;
use crate::store::{ProviderStore, ResolvedModel};

/// What a rule allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleMode {
    /// No restriction: the project sends where it sends today.
    #[default]
    Any,
    /// Providers whose address is local (`is_local_url`).
    LocalOnly,
    /// The providers listed in `providers`.
    Allow,
}

/// A coder profile the owner allows for a project, and where he says it sends the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CoderAllow {
    pub profile: String,
    pub sends_to: String,
}

/// The rule of one project folder.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProjectRule {
    #[serde(default)]
    pub mode: RuleMode,
    /// For `allow`: provider ids (any key of it) or `<providerId>#<credential>` (that named key only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub coders: Vec<CoderAllow>,
}

/// The rule that applies to a folder, with the folder it was set for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub folder: String,
    pub rule: ProjectRule,
}

impl Applied {
    /// The project's name in a sentence: the last component of the rule's folder.
    pub fn name(&self) -> String {
        Path::new(&self.folder).file_name().map_or_else(|| self.folder.clone(), |n| n.to_string_lossy().to_string())
    }

    /// Whether anything is refused under this rule.
    pub fn restricts(&self) -> bool {
        self.rule.mode != RuleMode::Any
    }
}

/// The daemon's rules: a folder to the rule that applies to it (`Ok(None)`: no rule), or why the rules cannot be read.
pub type RuleSource = Arc<dyn Fn(&str) -> Result<Option<Applied>, String> + Send + Sync>;

/// `path` without `.` and `..`, by its text alone (a folder that no longer exists).
pub fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The canonical form of a folder: symlinks resolved when it exists, else `.` and `..` taken out.
pub fn canonical(folder: &str) -> PathBuf {
    std::fs::canonicalize(folder).unwrap_or_else(|_| lexical(Path::new(folder)))
}

/// The rule for `folder` among `rules` (keyed by folder): the deepest rule whose folder is `folder` or contains it, by whole path
/// components. Both sides are made canonical first, so a symlink, `..` and a subfolder find the project's rule.
pub fn find(rules: &BTreeMap<String, ProjectRule>, folder: &str) -> Option<Applied> {
    if folder.trim().is_empty() {
        return None;
    }
    let wanted = canonical(folder.trim());
    rules
        .iter()
        .filter_map(|(key, rule)| {
            let base = canonical(key);
            wanted.starts_with(&base).then(|| (base.components().count(), Applied { folder: key.clone(), rule: rule.clone() }))
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, applied)| applied)
}

/// The words of a rule: "allows only local providers", "allows only Ollama, Anthropic (work)".
pub fn rule_words(applied: &Applied, providers: &ProviderStore) -> String {
    match applied.rule.mode {
        RuleMode::Any => "allows any provider".into(),
        RuleMode::LocalOnly => "allows only local providers".into(),
        RuleMode::Allow if applied.rule.providers.is_empty() => "allows no provider".into(),
        RuleMode::Allow => {
            let names: Vec<String> = applied
                .rule
                .providers
                .iter()
                .map(|entry| {
                    let (pid, credential) = crate::store::split_account(entry);
                    let name = providers.provider(pid).map_or_else(|| pid.to_string(), |p| p.name);
                    credential.map_or(name.clone(), |c| format!("{name} ({c})"))
                })
                .collect();
            format!("allows only {}", names.join(", "))
        }
    }
}

/// Whether the rule allows `provider` with the key `credential` (none: the provider's own).
pub fn allows(rule: &ProjectRule, provider: &ProviderEntry, credential: Option<&str>) -> bool {
    match rule.mode {
        RuleMode::Any => true,
        RuleMode::LocalOnly => crate::local::is_local_url(&provider.api.base_url),
        RuleMode::Allow => rule.providers.iter().any(|entry| {
            let (pid, named) = crate::store::split_account(entry);
            pid == provider.id && named.is_none_or(|n| Some(n) == credential)
        }),
    }
}

/// Whether the rule allows the coder profile `profile` (named with an explicit allow).
pub fn allows_coder(rule: &ProjectRule, profile: &str) -> bool {
    rule.mode == RuleMode::Any || rule.coders.iter().any(|c| c.profile == profile)
}

impl ProviderStore {
    /// The daemon's rules (routes.md section 12.5): asked for the rule of a folder before a request of a project is sent.
    pub fn set_rule_source(&self, source: RuleSource) {
        *self.rules.write().unwrap() = Some(source);
    }

    /// The rule that applies to `project`, or why the rules cannot be read. No source: no rule.
    pub fn rule_for(&self, project: &str) -> Result<Option<Applied>, String> {
        let source = self.rules.read().unwrap().clone();
        match source {
            Some(source) => source(project),
            None => Ok(None),
        }
    }

    /// Why `resolved` must not be sent the content of `project`, as the sentence the turn ends with; `None`: it may.
    pub fn refusal_of(&self, project: &str, resolved: &ResolvedModel) -> Option<String> {
        let applied = match self.rule_for(project) {
            Ok(Some(a)) => a,
            Ok(None) => return None,
            Err(e) => return Some(format!("not sent: the project rules cannot be read ({e}); nothing of a project is sent until they can")),
        };
        if allows(&applied.rule, &resolved.provider, resolved.credential.as_deref()) {
            return None;
        }
        let model = resolved.model.id.strip_prefix("models/").unwrap_or(&resolved.model.id);
        let at = match &resolved.credential {
            Some(c) => format!("{} ({c})", resolved.provider.name),
            None => resolved.provider.name.clone(),
        };
        Some(format!("not sent: project {} {}; {model} is at {at} ({})", applied.name(), rule_words(&applied, self), resolved.provider.api.base_url.trim_end_matches('/')))
    }

    /// `refusal_of` for a model ref (a route: each entry; refused only when no entry is allowed). A ref that does not resolve is not
    /// refused here: the request fails with its own error, and the walk skips it.
    pub fn project_refusal(&self, project: &str, model_ref: &str) -> Option<String> {
        let refs = match self.route_entries(model_ref) {
            Ok(Some(entries)) => entries,
            _ => vec![model_ref.to_string()],
        };
        let mut first = None;
        for r in refs {
            let Ok(resolved) = self.resolve(&r) else { continue };
            match self.refusal_of(project, &resolved) {
                None => return None,
                Some(why) => {
                    first.get_or_insert(why);
                }
            }
        }
        first
    }

    /// Whether `project` restricts anything: a rule other than `any`, or rules that cannot be read (fail closed).
    pub fn restricts(&self, project: &str) -> bool {
        !matches!(self.rule_for(project), Ok(None)) && !matches!(self.rule_for(project), Ok(Some(a)) if !a.restricts())
    }

    /// Whether content of `project` (a memory written in its turn) may go into a turn of `turn_project` whose requests may reach the
    /// models `refs` (memory.md section 12.3). The provider layer checks the turn's project, not the content's, so this is the only
    /// guard there and it fails closed: every model of `refs` (a route: each entry) that the turn's own rule does not refuse must be one
    /// `project`'s rule allows. Rules that cannot be read, or no model that resolves: no.
    pub fn content_may_reach(&self, project: &str, turn_project: Option<&str>, refs: &[String]) -> bool {
        match self.rule_for(project) {
            Err(_) => return false,
            Ok(None) => return true,
            Ok(Some(a)) if !a.restricts() => return true,
            Ok(Some(_)) => {}
        }
        let turn_project = turn_project.filter(|p| !p.trim().is_empty());
        let mut resolved_any = false;
        for model_ref in refs.iter().filter(|r| !r.trim().is_empty()) {
            let entries = match self.route_entries(model_ref) {
                Ok(Some(entries)) => entries,
                _ => vec![model_ref.clone()],
            };
            for entry in entries {
                let Ok(resolved) = self.resolve(&entry) else { continue };
                resolved_any = true;
                // A model the turn's own rule refuses is never sent anything of the turn.
                if turn_project.is_some_and(|t| self.refusal_of(t, &resolved).is_some()) {
                    continue;
                }
                if self.refusal_of(project, &resolved).is_some() {
                    return false;
                }
            }
        }
        resolved_any
    }
}

#[cfg(test)]
mod tests;
