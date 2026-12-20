//! `providers.json` schema version 3 (models.md section 15.1): the six OpenCode providers of the split templates become one
//! `opencode` provider (and one `opencode-go`) when they hold the same key. The function works on the file in memory; the store
//! backs the file up first and saves after, and the daemon rewrites the references of the settings with the map it returns.

use std::collections::BTreeMap;

use crate::config::{ApiConfig, ApiType, ProviderEntry, ProvidersFile, Routing};
use crate::discovery::same_model;

const ZEN: [&str; 3] = ["opencode-zen-chat", "opencode-zen-messages", "opencode-zen-responses"];
const GO: [&str; 3] = ["opencode-go-chat", "opencode-go-messages", "opencode-go-responses"];

/// What the migration did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Migrated {
    /// Old provider id to the id of the provider that took its models.
    pub moved: BTreeMap<String, String>,
    /// Lines for the log: what was merged, what was left alone and why.
    pub notes: Vec<String>,
    /// Provider ids that no longer exist (their keyring entries go).
    pub removed: Vec<String>,
}

impl Migrated {
    /// `<oldId>::<model>` as it reads after the migration: `Some(new)` when the provider moved and the model is in the new one,
    /// `None` when nothing changes (not one of the moved, or no such model: the reference is kept, and the caller says so).
    pub fn new_ref(&self, file: &ProvidersFile, old_ref: &str) -> Option<String> {
        let (old, model) = old_ref.split_once("::")?;
        let new = self.moved.get(old)?;
        let row = file.providers.get(new)?.models.iter().find(|m| same_model(&m.id, model))?;
        Some(format!("{new}::{}", row.id))
    }
}

fn free_id(file: &ProvidersFile, wanted: &str) -> String {
    let mut id = wanted.to_string();
    let mut n = 2;
    while file.providers.contains_key(&id) {
        id = format!("{wanted}-{n}");
        n += 1;
    }
    id
}

fn fold(file: &mut ProvidersFile, templates: &[&str], new_template: &str, name: &str, base: &str, out: &mut Migrated) {
    let mut group: Vec<String> = file.order.iter().filter(|id| file.providers.get(*id).is_some_and(|p| templates.contains(&p.template_id.as_str()))).cloned().collect();
    for (id, p) in &file.providers {
        if templates.contains(&p.template_id.as_str()) && !group.contains(id) {
            group.push(id.clone());
        }
    }
    if group.is_empty() {
        return;
    }
    let mut keys: Vec<&str> = group.iter().map(|id| file.providers[id].api_key.as_str()).filter(|k| !k.is_empty()).collect();
    keys.sort_unstable();
    keys.dedup();
    if keys.len() > 1 {
        out.notes.push(format!("opencode migration: {} providers of {name} hold {} different keys; they are left as they are", group.len(), keys.len()));
        return;
    }
    let key = keys.first().map(|k| k.to_string()).unwrap_or_default();
    let new_id = free_id(file, new_template);
    let mut entry = ProviderEntry {
        id: new_id.clone(),
        name: name.to_string(),
        template_id: new_template.to_string(),
        enabled: group.iter().any(|id| file.providers[id].enabled),
        api: ApiConfig { api_type: ApiType::OpenaiChatCompletions, base_url: base.to_string(), headers: Default::default(), auth: None, routing: Some(Routing::Opencode) },
        api_key: key,
        api_key_ref: None,
        models: Vec::new(),
        models_fetched_at: None,
        last_error: String::new(),
        caching: None,
        machine: None,
    };
    for id in &group {
        let old = &file.providers[id];
        for row in &old.models {
            if entry.models.iter().any(|m| same_model(&m.id, &row.id)) {
                out.notes.push(format!("opencode migration: '{}' of {id} is already in {new_id}: the first one is kept", row.id));
                continue;
            }
            let mut row = row.clone();
            row.api_type = row.api_type.or(Some(old.api.api_type));
            entry.models.push(row);
        }
    }
    let at = file.order.iter().position(|id| group.contains(id)).unwrap_or(file.order.len());
    file.order.retain(|id| !group.contains(id));
    file.order.insert(at.min(file.order.len()), new_id.clone());
    for id in &group {
        file.providers.remove(id);
        out.moved.insert(id.clone(), new_id.clone());
        out.removed.push(id.clone());
    }
    out.notes.push(format!("opencode migration: {} providers became {new_id} ({} models)", group.len(), entry.models.len()));
    file.providers.insert(new_id, entry);
}

/// Fold the split OpenCode providers of `file` (in memory).
pub fn opencode(file: &mut ProvidersFile) -> Migrated {
    let mut out = Migrated::default();
    fold(file, &ZEN, "opencode", "OpenCode", "https://opencode.ai/inference", &mut out);
    fold(file, &GO, "opencode-go", "OpenCode Go", "https://opencode.ai/inference/go", &mut out);
    out
}
