//! `settings.routing` (routes.md section 1): the routes the owner defines. The structure is checked when the section is saved
//! (`validate`); what needs the providers (the model exists, has the role, the credential exists) is checked by `check_models`
//! on the patch of `PUT /api/settings`.

use std::collections::BTreeMap;

use kagent_providers::store::{valid_name, ROUTE_PROVIDER};
use kagent_providers::ProviderStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sections::SectionError;
use crate::settings::Settings;

const MAX_ROUTES: usize = 20;
const MAX_ENTRIES: usize = 8;

/// What the route is for: the Brain and the other text jobs, or the reading of images.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Job {
    Chat,
    Vision,
}

/// One model of a route, and the credential of its provider to use (none: the provider's own key).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Entry {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<String>,
}

impl Entry {
    /// The ref the providers resolve: `<provider>#<credential>::<model>` or the plain one.
    pub fn concrete(&self) -> String {
        match (&self.credential, self.model.split_once("::")) {
            (Some(c), Some((p, m))) => format!("{p}#{c}::{m}"),
            _ => self.model.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Route {
    pub job: Job,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RoutingSection {
    pub routes: BTreeMap<String, Route>,
}

impl RoutingSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: "routing".into(), message };
        if self.routes.len() > MAX_ROUTES {
            return Err(bad(format!("at most {MAX_ROUTES} routes")));
        }
        for (name, route) in &self.routes {
            if !valid_name(name) {
                return Err(bad(format!("a route name is 1 to 32 characters of letters, digits, '.', '_' and '-', not '{name}'")));
            }
            if route.entries.is_empty() || route.entries.len() > MAX_ENTRIES {
                return Err(bad(format!("route {name}: 1 to {MAX_ENTRIES} entries")));
            }
            for (i, e) in route.entries.iter().enumerate() {
                match e.model.split_once("::") {
                    Some((p, m)) if !p.is_empty() && !m.is_empty() && p != ROUTE_PROVIDER && !p.contains('#') => {}
                    _ => return Err(bad(format!("route {name}: '{}' is not a model ref <providerId>::<modelId> (a route cannot hold a route)", e.model))),
                }
                if e.credential.as_deref().is_some_and(|c| !valid_name(c)) {
                    return Err(bad(format!("route {name}: a credential name is 1 to 32 characters of letters, digits, '.', '_' and '-'")));
                }
                if route.entries[..i].contains(e) {
                    return Err(bad(format!("route {name}: '{}' is there twice", e.model)));
                }
            }
        }
        Ok(())
    }
}

impl Settings {
    pub fn routing_config(&self) -> RoutingSection {
        self.section::<RoutingSection>("routing").unwrap_or_default()
    }
}

/// The name of a route ref (`route::main`).
pub fn route_name(model_ref: &str) -> Option<&str> {
    model_ref.strip_prefix("route::").filter(|n| !n.is_empty())
}

/// The routes that name `credential` of `provider`.
pub fn using(settings: &Settings, provider: &str, credential: &str) -> Vec<String> {
    settings
        .routing_config()
        .routes
        .into_iter()
        .filter(|(_, r)| r.entries.iter().any(|e| e.credential.as_deref() == Some(credential) && e.model.split_once("::").is_some_and(|(p, _)| p == provider)))
        .map(|(name, _)| name)
        .collect()
}

/// The patch of `PUT /api/settings`, as far as it touches routes, against the providers: every entry's model exists and can do the
/// job, its credential exists. Entries of other routes are not looked at again.
pub fn check_models(store: &ProviderStore, patch: &Value) -> Result<(), String> {
    let Some(routes) = patch.get("routing").and_then(|r| r.get("routes")).and_then(Value::as_object) else { return Ok(()) };
    for (name, route) in routes.iter().filter(|(_, r)| !r.is_null()) {
        let Ok(route) = serde_json::from_value::<Route>(route.clone()) else { continue };
        for e in &route.entries {
            let Ok(m) = store.resolve(&e.concrete()) else {
                let why = match e.credential.as_deref() {
                    Some(c) if store.resolve(&e.model).is_ok() => format!("provider has no credential '{c}'"),
                    _ => "unknown model".into(),
                };
                return Err(format!("route {name}: {}: {why}", e.model));
            };
            if !m.model.roles.iter().any(|r| r == "chat") {
                return Err(format!("route {name}: {} is not a chat model (its roles: {})", e.model, if m.model.roles.is_empty() { "no role".into() } else { m.model.roles.join(", ") }));
            }
            if route.job == Job::Vision && !m.config.supports_image {
                return Err(format!("route {name}: {} does not accept images, so it cannot be in a vision route", e.model));
            }
        }
    }
    Ok(())
}

/// The model settings that hold a route ref name a route that exists, and one of the right job (`visionModel` takes `vision`
/// routes, the others `chat`). Checked on the settings as they would be after a patch.
pub fn check_refs(settings: &Settings) -> Result<(), String> {
    let routing = settings.routing_config();
    let vision = settings.extra.get("visionModel").and_then(Value::as_str).unwrap_or("");
    let held = [("chatModel", settings.chat_model.as_str(), Job::Chat), ("fallbackModel", settings.fallback_model.as_str(), Job::Chat), ("fastModel", settings.fast_model.as_str(), Job::Chat), ("visionModel", vision, Job::Vision)];
    for (key, value, job) in held {
        let Some(name) = route_name(value) else { continue };
        match routing.routes.get(name) {
            None => return Err(format!("{key}: there is no route '{name}'")),
            Some(r) if r.job != job => return Err(format!("{key}: route '{name}' is a {} route", if r.job == Job::Vision { "vision" } else { "chat" })),
            Some(_) => {}
        }
    }
    if settings.live_model.starts_with("route::") {
        return Err("liveModel cannot be a route".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
