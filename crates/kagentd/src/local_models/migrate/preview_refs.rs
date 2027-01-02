//! The half of the preview about references (local-models.md section 13D.2): each ref found with its new value or why it stays, the
//! project rules that name an Ollama provider, each Ollama provider and what keeps it on, and the owner's values on the Ollama rows.

use std::path::PathBuf;

use serde_json::{json, Map, Value};

use super::plan::{refusal, Preview, ProviderRow, RefRow, RuleRow};
use super::refs::{self, Found, Place};
use super::super::{pull, LocalModels};
use super::targets::Action;

/// The profile files, and the files of workflows and flows, looked at.
pub fn ref_files(lm: &LocalModels) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut definitions = refs::files_of(&lm.dirs.config.join("workflows"), &["yaml", "yml"]);
    definitions.extend(refs::files_of(&lm.dirs.config.join("flows"), &["yaml", "yml"]));
    (refs::files_of(&lm.dirs.config.join("agents"), &["md"]), definitions)
}

/// Every reference to one of `ids`: the settings, then the profiles, then the workflows and the flows.
pub fn find_all(lm: &LocalModels, ids: &[String]) -> Vec<Found> {
    let settings = serde_json::to_value(&*lm.settings.read().unwrap()).unwrap_or(Value::Null);
    let (agents, workflows) = ref_files(lm);
    let mut found = refs::in_settings(&settings, ids);
    found.extend(refs::in_files(&agents, "agents", ids));
    let (flows, workflows): (Vec<PathBuf>, Vec<PathBuf>) = workflows.into_iter().partition(|f| f.parent().is_some_and(|d| d.ends_with("flows")));
    found.extend(refs::in_files(&workflows, "workflows", ids));
    found.extend(refs::in_files(&flows, "flows", ids));
    found
}

/// The project rules that name one of `ids` in `providers`, with the router id to add after it.
pub fn rules_naming(settings: &Value, ids: &[String], router: &str) -> Vec<RuleRow> {
    let Some(rules) = settings.get(crate::project_rules::KEY).and_then(|r| r.get("rules")).and_then(Value::as_object) else { return Vec::new() };
    rules
        .iter()
        .filter_map(|(folder, rule)| {
            let providers: Vec<String> = rule.get("providers")?.as_array()?.iter().filter_map(Value::as_str).map(str::to_string).collect();
            let names = providers.iter().any(|p| ids.iter().any(|i| kagent_providers::split_account(p).0 == i.as_str()));
            (names && !providers.iter().any(|p| p == router)).then(|| RuleRow { folder: folder.clone(), providers, add: router.to_string() })
        })
        .collect()
}

pub fn fill(lm: &LocalModels, p: &mut Preview, ids: &[String]) {
    let router = lm.router_id();
    let found = find_all(lm, ids);
    for f in found {
        let row = p.models.iter().position(|m| refs::names(&f.model, &m.name));
        let r = row.map(|i| &p.models[i]);
        let (new, why) = match (refusal(f.need, r), r) {
            (Some(why), _) => (None, why),
            (None, Some(r)) => {
                let why = if r.action == Action::CopyIfAllowed { "moves when its file is copied (tick Copy), after the router loaded it" } else { "moves after the router loaded the file" };
                (r.preset_id.as_ref().map(|id| format!("{router}::{id}")), why.to_string())
            }
            (None, None) => (None, "no file of this model on this machine: it stays on Ollama".to_string()),
        };
        p.refs.push(RefRow { at: f.at.clone(), old: f.old.clone(), new, why });
        p.found.push((f, row));
    }
    let settings = serde_json::to_value(&*lm.settings.read().unwrap()).unwrap_or(Value::Null);
    p.project_rules = rules_naming(&settings, ids, &router);
    let (agents, workflows) = ref_files(lm);
    for o in lm.ollama_providers() {
        let local = pull::is_local(&o.api.base_url);
        let mut kept: Vec<String> = Vec::new();
        if local {
            kept.extend(p.refs.iter().zip(&p.found).filter(|(r, (f, _))| r.new.is_none() && f.provider == o.id).map(|(r, _)| format!("{} ({})", r.at, r.old)));
            // A mention that is not a `model:` line found above (a list item, a comment) keeps it on too.
            let lines_found: Vec<(PathBuf, usize)> = p.found.iter().filter_map(|(f, _)| match &f.place {
                Place::File { file, line } => Some((file.clone(), *line)),
                Place::Settings { .. } => None,
            }).collect();
            let needle = format!("{}::", o.id);
            for file in agents.iter().chain(&workflows) {
                let Ok(text) = std::fs::read_to_string(file) else { continue };
                for (i, line) in text.split('\n').enumerate() {
                    if line.contains(&needle) && !lines_found.contains(&(file.clone(), i + 1)) {
                        kept.push(format!("{}:{} names {}", file.display(), i + 1, o.id));
                    }
                }
            }
            // A model of its rows that stays on Ollama keeps it on, or it would vanish from the chooser.
            for row in &o.models {
                if !p.models.iter().any(|m| m.action.moves() && refs::names(&row.id, &m.name)) {
                    kept.push(format!("model {} stays on Ollama (no file of it moves)", row.id));
                }
            }
        } else {
            kept.push("not migrated: not on this machine".into());
        }
        let disable_after = local && kept.is_empty() && o.enabled;
        p.providers.push(ProviderRow { id: o.id.clone(), name: o.name.clone(), local, enabled: o.enabled, disable_after, kept_by: kept });
        if !local {
            continue;
        }
        // The owner's values on the rows of moved models: not carried over, listed.
        for row in &o.models {
            let Some(m) = p.models.iter().find(|m| m.action.moves() && refs::names(&row.id, &m.name)) else { continue };
            let mut values = Map::new();
            if let Some(c) = row.config.context_window {
                values.insert("contextWindow".into(), json!(c));
            }
            if let Some(t) = row.config.supports_tool_call {
                values.insert("supportsToolCall".into(), json!(t));
            }
            if row.roles_pinned {
                values.insert("roles".into(), json!(row.roles));
            }
            if !values.is_empty() {
                p.owner_values.push(json!({"ref": format!("{}::{}", o.id, row.id), "model": m.name, "values": values}));
            }
        }
    }
}
