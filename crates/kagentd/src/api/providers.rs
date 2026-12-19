//! The provider routes (api.md section 3, models.md section 4). The work is in
//! functions over the store, tested without a server (`tests.rs`): a second daemon
//! cannot run next to the owner's. The axum handlers wrap them.

mod reason;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_opencode;
#[cfg(test)]
mod tests_media;

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use kagent_core::model::ModelClient as _;
use kagent_providers::store::{ProviderPatch, Refused};
use kagent_providers::{ApiType, ProviderStore};

use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::settings::Settings;
use crate::AppState;

/// The four message formats, as `apiType` takes them.
const API_TYPES: [&str; 5] = ["anthropic-messages", "openai-chat-completions", "openai-responses", "ollama-native", "gemini-generate-content"];

/// The fields of a model's `config` the API takes; another key is a typo.
const CONFIG_FIELDS: [&str; 12] = [
    "enabled", "contextWindow", "maxOutputTokens", "supportsToolCall", "supportsImage", "reasoningLevels", "reasoningPatches", "supportsLive", "supportsJsonSchema", "liveProtocol",
    "requestPatch", "roles",
];

/// The models the settings name, `(setting, model ref)`: what a removed model may
/// still hold, and what keeps its roles at a load.
pub fn named_models(s: &Settings) -> Vec<(&'static str, String)> {
    let vision = s.extra.get("visionModel").and_then(Value::as_str).unwrap_or("");
    let image = s.extra.get("imageModel").and_then(Value::as_str).unwrap_or("");
    let video = s.extra.get("videoModel").and_then(Value::as_str).unwrap_or("");
    let music = s.extra.get("musicModel").and_then(Value::as_str).unwrap_or("");
    [("chatModel", s.chat_model.as_str()), ("fastModel", s.fast_model.as_str()), ("fallbackModel", s.fallback_model.as_str()), ("visionModel", vision), ("imageModel", image), ("videoModel", video), ("musicModel", music), ("liveModel", s.live_model.as_str())]
        .into_iter()
        .filter(|(_, r)| !r.is_empty())
        .map(|(key, r)| (key, r.to_string()))
        .collect()
}

fn as_named<'a>(named: &'a [(&'static str, String)]) -> Vec<(&'a str, &'a str)> {
    named.iter().map(|(key, r)| (*key, r.as_str())).collect()
}

fn refused(e: Refused) -> HttpError {
    match e {
        Refused::Invalid(message) => bad_request(message),
        Refused::Conflict(message) => HttpError(StatusCode::CONFLICT, "conflict", message),
        Refused::UnknownProvider => not_found("unknown provider"),
        Refused::NotSaved(message) => HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", message),
    }
}

/// What the typed patch cannot say: a key of a model's `config` that is no field, and
/// a number that is not a whole one (the parser's message would not name the field).
fn check_config_shape(body: &Value) -> Result<(), HttpError> {
    for m in body.get("models").and_then(Value::as_array).into_iter().flatten() {
        let id = m.get("id").and_then(Value::as_str).unwrap_or("?");
        for (field, value) in m.get("config").and_then(Value::as_object).into_iter().flatten() {
            if !CONFIG_FIELDS.contains(&field.as_str()) {
                return Err(bad_request(format!("config.{field} of '{id}' is not a model setting")));
            }
            let number = matches!(field.as_str(), "contextWindow" | "maxOutputTokens");
            if number && !value.is_null() && !value.is_u64() {
                return Err(bad_request(format!("config.{field} of '{id}': a whole number above 0")));
            }
        }
    }
    Ok(())
}

/// The body of `POST /api/providers`: the template, its key, and for `custom` a name
/// and a base URL. `apiType` is one of the four formats (models.md section 4).
pub fn add(store: &ProviderStore, body: &Value) -> ApiResult<Value> {
    let template_id = body.get("templateId").and_then(Value::as_str).ok_or_else(|| bad_request("templateId required"))?;
    let text = |key: &str| body.get(key).and_then(Value::as_str).map(str::to_string);
    let api_type = match body.get("apiType") {
        None | Some(Value::Null) => None,
        Some(v) => Some(serde_json::from_value::<ApiType>(v.clone()).map_err(|_| bad_request(format!("apiType must be one of {}", API_TYPES.join(", "))))?),
    };
    let headers: BTreeMap<String, String> = body
        .get("headers")
        .and_then(Value::as_object)
        .map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect())
        .unwrap_or_default();
    let p = store.add_from_template(template_id, text("name"), text("baseUrl"), text("apiKey"), headers, api_type).map_err(|e| HttpError(StatusCode::BAD_REQUEST, "invalid_input", format!("{e:#}")))?;
    Ok(store.view(&p))
}

/// The body of `PUT /api/providers/:id`: every key of models.md section 4, checked as
/// a whole by the store before anything is written.
pub fn update(store: &ProviderStore, settings: &Settings, id: &str, body: &Value) -> ApiResult<Value> {
    check_config_shape(body)?;
    let patch: ProviderPatch = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("{e}")))?;
    let p = store.patch(id, &patch, &as_named(&named_models(settings))).map_err(refused)?;
    Ok(store.view(&p))
}

/// `GET /api/models` (models.md section 4): `chat`, `fast` and `vision` list the
/// models with role `chat`, `live` those with role `live`. Enabled models only. Each row says whether its
/// provider is `local` and whether the model is `free` (chooser.md section 2).
pub fn model_lists(store: &ProviderStore) -> Value {
    let mut out: BTreeMap<&str, Vec<Value>> = [("chat", Vec::new()), ("fast", Vec::new()), ("live", Vec::new()), ("vision", Vec::new()), ("image", Vec::new()), ("video", Vec::new()), ("music", Vec::new()), ("embedding", embedding_models(store))].into_iter().collect();
    let names: BTreeMap<String, (String, bool)> = store.providers().providers.into_iter().map(|(id, p)| (id, (p.name, kagent_providers::is_local_url(&p.api.base_url)))).collect();
    for (pid, model, config) in store.enabled_models() {
        let (provider_name, local) = names.get(&pid).cloned().unwrap_or_else(|| (pid.clone(), false));
        let details = model.details.as_ref();
        let caps = model.effective_capabilities().0;
        let free = kagent_providers::local::is_free_id(&model.id) || details.is_some_and(|d| d.free);
        // A free model of OpenCode that has not answered this owner's key is listed and cannot be picked (models.md section 15).
        let locked = details.is_some_and(|d| d.locked());
        let price = details.and_then(|d| d.input_price.zip(d.output_price)).map(|(input, output)| json!({"input": input, "output": output}));
        let view = || {
            json!({"id": model.id, "name": model.name, "ref": format!("{pid}::{}", model.id), "providerId": pid, "providerName": provider_name, "local": local, "free": free,
                   "locked": locked, "lockedReason": locked.then_some(kagent_providers::store::FREE_LOCKED), "price": price, "config": config,
                   "makes": caps.output, "accepts": caps.input, "imagePrice": details.and_then(|d| d.image_price)})
        };
        if model.roles.iter().any(|r| r == "chat") {
            for role in ["chat", "fast", "vision"] {
                out.get_mut(role).expect("a list above").push(view());
            }
        }
        if model.roles.iter().any(|r| r == "live") {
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
    }
    Value::Object(out.into_iter().map(|(k, v)| (k.to_string(), Value::Array(v))).collect())
}

/// The models that can make vectors (models.md section 13): enabled models of enabled providers whose list says `embedding`, or, with
/// no list, whose id reads as one (Ollama's `nomic-embed-text`). Each `{ref, id, name, providerId, providerName, local}`.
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
                out.push(json!({"ref": format!("{pid}::{}", m.id), "id": m.id, "name": m.name, "providerId": pid, "providerName": p.name, "local": kagent_providers::is_local_url(&p.api.base_url)}));
            }
        }
    }
    out
}

/// `chatModelValid` of `GET /api/state`: true only when the chat model can be used
/// (models.md section 4).
pub fn chat_model_valid(store: &ProviderStore, chat_model: &str) -> bool {
    store.usable(chat_model).is_some()
}

/// The role check of `PUT /api/settings`: a live model cannot answer text turns, and
/// the reverse (as before); a model without role `chat` cannot become `chatModel`,
/// `fastModel`, `fallbackModel` or `visionModel` (models.md section 4); a `visionModel` also needs
/// `supportsImage` in its resolved config (vision.md section 2). A reference
/// the providers do not know is not refused here.
pub fn check_model_roles(store: &ProviderStore, patch: &Value) -> Result<(), HttpError> {
    for key in ["chatModel", "fastModel", "fallbackModel", "visionModel", "imageModel", "videoModel", "musicModel", "liveModel"] {
        let Some(r) = patch.get(key).and_then(Value::as_str).filter(|r| !r.is_empty()) else { continue };
        if key == "videoModel" || key == "musicModel" {
            // A job of media.md section 9.4 takes a model that makes that kind; a route is for text turns.
            let video = key == "videoModel";
            let makes = store.resolve(r).is_ok_and(|m| if video { m.model.makes_video() } else { m.model.makes_music() });
            if !makes {
                let what = if video { "make video; switch on Makes video in the model's dialog (Settings -> Models), or pick another" } else { "make music (a speech or live voice model does not); pick a music model such as lyria" };
                return Err(bad_request(format!("{r} cannot {what}")));
            }
            continue;
        }
        if key == "imageModel" {
            // The image job takes a model that makes images (media.md section 1); a route is for text turns.
            let makes = store.resolve(r).is_ok_and(|m| m.model.roles.iter().any(|x| x == "image") && m.model.makes_images());
            if !makes {
                return Err(bad_request(format!("{r} cannot make images; switch on \"Makes images\" in the model's dialog (Settings -> Models), or pick another")));
            }
            continue;
        }
        let Ok(m) = store.resolve(r) else { continue };
        let live = m.is_live();
        if key != "liveModel" && m.locked() {
            return Err(bad_request(format!("{r}: {}; pick another model, or Test it in Settings -> Models first", kagent_providers::store::FREE_LOCKED)));
        }
        if key == "liveModel" {
            if !live {
                return Err(bad_request(format!("{r} is not a live voice model; pick a Gemini *-live model")));
            }
            continue;
        }
        if live {
            return Err(bad_request(format!("{r} is a live voice model and cannot answer text chat; pick a text model (e.g. a Gemini flash model) and set it as the Voice tab's live model instead")));
        }
        if !m.model.roles.iter().any(|x| x == "chat") {
            let roles = if m.model.roles.is_empty() { "no role".to_string() } else { m.model.roles.join(", ") };
            return Err(bad_request(format!("{r} is not a chat model (its roles: {roles}); give it the chat role in its model settings, or pick another")));
        }
        // A vision model must read images itself (vision.md section 2): "supportsImage" of its resolved config.
        if key == "visionModel" && !m.config.supports_image {
            return Err(bad_request(format!("{r} cannot read images; switch on \"Accepts images\" in the model's dialog (Settings -> Models), or pick another")));
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ handlers

pub async fn provider_templates(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(super::ok_json(json!({"templates": st.providers.templates()})))
}

/// `GET /api/providers`: the rows of the store, each with its tightest limit (usage.md section 5).
pub async fn list_providers(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let mut rows = st.providers.masked();
    st.usage.add_tightest(&mut rows, chrono::Local::now());
    Ok(super::ok_json(json!({"providers": rows})))
}

pub async fn add_provider(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let mut view = add(&st.providers, &body)?;
    // A provider whose models come from its own list (OpenCode, OpenRouter) is useful only with them: fetch at once. A failure is left on the
    // card ("Fetch models" again), not refused: the provider is added.
    let id = view["id"].as_str().unwrap_or_default().to_string();
    if st.providers.provider(&id).is_some_and(|p| p.models.is_empty() && kagent_providers::listing::source_of(&p.api) != kagent_providers::listing::Source::Plain) {
        if let Ok(p) = refresh_models(&st.providers, &id).await {
            view = st.providers.view(&p);
        }
    }
    // Its quota endpoint, when its template names one, is asked at once (usage.md section 15.2).
    let _ = st.usage.ask_quota(&id, crate::usage::schedule::Reason::Added);
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

pub async fn provider_order(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let order: Vec<String> = body
        .get("order")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .ok_or_else(|| bad_request("order array required"))?;
    st.providers.set_order(order).map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn update_provider(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let view = update(&st.providers, &st.settings.read().unwrap(), &id, &body)?;
    // A new key or an enabled provider: its quota endpoint is asked (the gap of the schedule still holds).
    let _ = st.usage.ask_quota(&id, crate::usage::schedule::Reason::Added);
    Ok(super::ok_json(view))
}

/// Empty every model setting that names a model of provider `id`: deleting the
/// provider leaves no setting pointing at it. Answers whether one changed.
pub fn clear_provider_refs(s: &mut Settings, id: &str) -> bool {
    let prefix = format!("{id}::");
    let mut changed = false;
    for r in [&mut s.chat_model, &mut s.fast_model, &mut s.fallback_model, &mut s.live_model] {
        if r.starts_with(&prefix) {
            r.clear();
            changed = true;
        }
    }
    for key in ["visionModel", "imageModel", "videoModel", "musicModel"] {
        if s.extra.get(key).and_then(Value::as_str).is_some_and(|r| r.starts_with(&prefix)) {
            s.extra.insert(key.into(), Value::String(String::new()));
            changed = true;
        }
    }
    changed
}

pub async fn delete_provider(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    st.providers.delete(&id).map_err(|e| not_found(format!("{e:#}")))?;
    let mut s = st.settings.write().unwrap();
    if clear_provider_refs(&mut s, &id) {
        s.save(&crate::paths::Paths::resolve().settings()).map_err(super::internal)?;
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// "Fetch models" of a provider (models.md section 3): the model list of the provider's own
/// API merged into its rows. The route and the local models page (after a download) use it.
pub async fn refresh_models(store: &ProviderStore, id: &str) -> ApiResult<kagent_providers::ProviderEntry> {
    let provider = store.provider(id).ok_or_else(|| not_found(format!("unknown provider {id}")))?;
    match kagent_providers::discovery::fetch_models(&provider).await {
        Ok(ids) => {
            // Merged into the entry as it is now, not the copy taken before the request:
            // a change saved while the fetch ran stays.
            store
                .update(id, |p| {
                    *p = kagent_providers::discovery::merge_models(p, ids);
                    p.models_fetched_at = Some(chrono::Utc::now().to_rfc3339());
                })
                .map_err(super::internal)
        }
        Err(e) => {
            store.set_error(id, &format!("{e:#}"));
            Err(HttpError(StatusCode::BAD_GATEWAY, "provider_error", format!("{e:#}")))
        }
    }
}

/// At the daemon's start: a provider whose list gives limits and APIs (OpenCode) and has rows with no details (the rows a migration
/// brought, or a list never fetched) is fetched once, so its models are routed and sized at the first turn.
pub async fn refresh_unlisted(store: &ProviderStore) {
    for p in store.providers().providers.into_values() {
        let listed = kagent_providers::listing::source_of(&p.api) == kagent_providers::listing::Source::Opencode;
        if p.enabled && listed && p.models.iter().any(|m| m.details.is_none()) {
            match refresh_models(store, &p.id).await {
                Ok(p) => tracing::info!("{}: model list fetched ({} models)", p.id, p.models.len()),
                Err(e) => tracing::warn!("{}: model list not fetched: {}", p.id, e.2),
            }
        }
    }
}

pub async fn fetch_models(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let p = refresh_models(&st.providers, &id).await?;
    Ok(super::ok_json(st.providers.view(&p)))
}

/// What a test with the owner's key said of a free model of OpenCode: 200 unlocks it, a refusal keeps it locked (models.md section 15).
pub fn remember_free_answer(store: &ProviderStore, provider_id: &str, model_id: &str, answered: bool) {
    let _ = store.update(provider_id, |p| {
        if let Some(d) = p.models.iter_mut().find(|m| m.id == model_id).and_then(|m| m.details.as_mut()) {
            d.free_answered = Some(answered);
        }
    });
}

pub async fn test_provider(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let model_id = body.get("modelId").and_then(Value::as_str).map(str::to_string);
    let provider = st.providers.provider(&id).ok_or_else(|| not_found(format!("unknown provider {id}")))?;
    let mid = model_id
        .or_else(|| provider.models.first().map(|m| m.id.clone()))
        .ok_or_else(|| bad_request("provider has no models; pass modelId"))?;
    if provider.api.base_url.trim().is_empty() {
        return Ok(super::ok_json(reason::no_endpoint()));
    }
    let start = std::time::Instant::now();
    let client = kagent_providers::ProvidersClient::new(st.providers.clone()).with_usage(st.usage.clone()).with_keep_alive(st.keeper.handle());
    let cancel = CancellationToken::new();
    let request = kagent_core::model::ModelRequest {
        model_ref: format!("{id}::{mid}"),
        system: String::new(),
        messages: vec![kagent_core::protocol::Message::user("Reply with exactly: OK")],
        tools: vec![],
        options: Default::default(),
        layout: Default::default(),
    };
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let result = tokio::time::timeout(std::time::Duration::from_secs(30), client.complete(request, tx, cancel)).await;
    let latency = start.elapsed().as_millis() as u64;
    let _ = st.usage.ask_quota(&id, crate::usage::schedule::Reason::Added);
    // A free model that answers only inside OpenCode's own client: the result of a test with the owner's key is remembered for it, so a
    // 200 makes it selectable and a refusal keeps it locked (models.md section 15). Any other failure says nothing about it.
    let gated = provider.models.iter().find(|m| m.id == mid).and_then(|m| m.details.as_ref()).is_some_and(|d| d.gated);
    let remember = |answered: bool| remember_free_answer(&st.providers, &id, &mid, answered);
    let body = match result {
        Ok(Ok(r)) => {
            if gated {
                remember(true);
            }
            json!({"ok": true, "latencyMs": latency, "reply": r.text, "unlocked": gated})
        }
        Ok(Err(e)) => {
            let text = format!("{e:#}");
            if gated && text.starts_with(kagent_providers::store::FREE_LOCKED) {
                remember(false);
            } else {
                st.providers.set_error(&id, &text);
            }
            reason::failure(latency, &text)
        }
        Err(_) => reason::failure(latency, "timed out after 30 s"),
    };
    Ok(super::ok_json(body))
}

pub async fn list_models(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let mut lists = model_lists(&st.providers);
    lists["routes"] = route_list(&st.settings.read().unwrap());
    Ok(super::ok_json(lists))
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
