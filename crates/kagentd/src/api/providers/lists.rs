//! The model lists of `GET /api/models` (models.md section 4, chooser.md section 2): split from providers.rs, by concern.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use serde_json::{json, Value};

use kagent_providers::ProviderStore;

use crate::server::ApiResult;
use crate::settings::Settings;
use crate::AppState;

/// `GET /api/models` (models.md section 4): `chat`, `fast` and `vision` list the
/// models with role `chat`, `live` those with role `live`. Enabled models only. Each row says whether its
/// provider is `local` and whether the model is `free` (chooser.md section 2).
pub fn model_lists(store: &ProviderStore) -> Value {
    let mut out: BTreeMap<&str, Vec<Value>> = [("chat", Vec::new()), ("fast", Vec::new()), ("live", Vec::new()), ("vision", Vec::new()), ("image", Vec::new()), ("video", Vec::new()), ("music", Vec::new()), ("decision", Vec::new()), ("embedding", embedding_models(store))].into_iter().collect();
    let entries = store.providers().providers;
    for (pid, model, config) in store.enabled_models() {
        let entry = entries.get(&pid);
        let (provider_name, local) = entry.map(|p| (p.name.clone(), kagent_providers::is_local(p))).unwrap_or_else(|| (pid.clone(), false));
        let tags = entry.map(|p| kagent_providers::tags::shown(p, &model, &config)).unwrap_or_default();
        let details = model.details.as_ref();
        let caps = model.effective_capabilities().0;
        let free = kagent_providers::local::is_free_id(&model.id) || details.is_some_and(|d| d.free);
        // A free model of OpenCode that has not answered this owner's key is listed and cannot be picked (models.md section 15).
        let locked = details.is_some_and(|d| d.locked());
        let price = details.and_then(|d| d.input_price.zip(d.output_price)).map(|(input, output)| json!({"input": input, "output": output}));
        let view = || {
            json!({"id": model.id, "name": model.name, "ref": format!("{pid}::{}", model.id), "providerId": pid, "providerName": provider_name, "local": local, "free": free,
                   "locked": locked, "lockedReason": locked.then_some(kagent_providers::store::FREE_LOCKED), "price": price, "config": config,
                   "makes": caps.output, "accepts": caps.input, "tags": tags, "imagePrice": details.and_then(|d| d.image_price)})
        };
        if model.answers_chat() {
            for role in ["chat", "fast", "vision"] {
                out.get_mut(role).expect("a list above").push(view());
            }
        }
        if model.roles.iter().any(|r| r == "live") && !model.is_decision() {
            out.get_mut("live").expect("a list above").push(view());
        }
        if model.roles.iter().any(|r| r == "image") {
            out.get_mut("image").expect("a list above").push(view());
        }
        // Video and music read the capabilities, not a stored role (media.md section 9.4).
        if model.makes_video() {
            out.get_mut("video").expect("a list above").push(view());
        }
        if model.makes_music() {
            out.get_mut("music").expect("a list above").push(view());
        }
        // A decision model is in this list only, marked for its badge (decision.md section 2).
        if model.decides() {
            let mut row = view();
            row["decision"] = Value::Bool(true);
            out.get_mut("decision").expect("a list above").push(row);
        }
    }
    Value::Object(out.into_iter().map(|(k, v)| (k.to_string(), Value::Array(v))).collect())
}

/// The models that can make vectors (models.md section 13): enabled models of enabled providers whose list says `embedding`, or, with
/// no list, whose id reads as one (Ollama's `nomic-embed-text`). Each `{ref, id, name, providerId, providerName, local, tags}`.
pub fn embedding_models(store: &ProviderStore) -> Vec<Value> {
    let mut out = Vec::new();
    for pid in store.providers().order {
        let Some(p) = store.provider(&pid).filter(|p| p.enabled) else { continue };
        for m in p.models.iter().filter(|m| m.enabled) {
            let is = match &m.details {
                Some(d) => d.kind == "embedding",
                None => m.roles.is_empty() && m.id.to_lowercase().contains("embed"),
            };
            if is {
                out.push(json!({"ref": format!("{pid}::{}", m.id), "id": m.id, "name": m.name, "providerId": pid, "providerName": p.name, "local": kagent_providers::is_local(&p), "tags": kagent_providers::tags::shown(&p, m, &store.configs(&p, m).1)}));
            }
        }
    }
    out
}

pub async fn list_models(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let mut lists = model_lists(&st.providers);
    lists["routes"] = route_list(&st.settings.read().unwrap());
    Ok(crate::api::ok_json(lists))
}

/// The routes as `GET /api/models` lists them for the chooser (routes.md section 8): `{ref, name, job, entries: [{model, credential}]}`.
pub fn route_list(settings: &Settings) -> Value {
    Value::Array(
        settings
            .routing_config()
            .routes
            .into_iter()
            .map(|(name, r)| json!({"ref": format!("route::{name}"), "name": name, "job": r.job, "entries": r.entries.iter().map(|e| json!({"model": e.model, "credential": e.credential})).collect::<Vec<_>>()}))
            .collect(),
    )
}
