//! The named credentials of a provider (routes.md section 4, api.md section 3): the names, never a key. The work is in functions over the
//! store, tested without a server; the axum handlers wrap them.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use kagent_providers::ProviderStore;

use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

/// `GET /api/providers/:id/credentials`: `{credentials: [{name, hasKey}]}`.
pub fn list(store: &ProviderStore, provider: &str) -> ApiResult<Value> {
    store.provider(provider).ok_or_else(|| not_found(format!("unknown provider {provider}")))?;
    Ok(json!({"credentials": store.credentials(provider)}))
}

/// `POST /api/providers/:id/credentials {name, apiKey}`.
pub fn add(store: &ProviderStore, provider: &str, body: &Value) -> ApiResult<Value> {
    store.provider(provider).ok_or_else(|| not_found(format!("unknown provider {provider}")))?;
    let text = |key: &str| body.get(key).and_then(Value::as_str).unwrap_or("");
    store.add_credential(provider, text("name"), text("apiKey")).map_err(|e| bad_request(format!("{e:#}")))?;
    Ok(json!({"credentials": store.credentials(provider)}))
}

/// `DELETE /api/providers/:id/credentials/:name`, refused (409) while a route names it (`in_use`: the routes that do).
pub fn remove(store: &ProviderStore, provider: &str, name: &str, in_use: &[String]) -> ApiResult<Value> {
    store.provider(provider).ok_or_else(|| not_found(format!("unknown provider {provider}")))?;
    if !in_use.is_empty() {
        return Err(HttpError(StatusCode::CONFLICT, "conflict", format!("{name} is used by the routes {}: take it out of them first", in_use.join(", "))));
    }
    if !store.remove_credential(provider, name).map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("{e:#}")))? {
        return Err(not_found(format!("provider {provider} has no credential {name}")));
    }
    Ok(json!({"credentials": store.credentials(provider)}))
}

pub async fn list_credentials(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(list(&st.providers, &id)?).into_response())
}

pub async fn add_credential(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(add(&st.providers, &id, &body)?).into_response())
}

pub async fn remove_credential(State(st): State<Arc<AppState>>, Path((id, name)): Path<(String, String)>) -> ApiResult<Response> {
    let in_use = crate::routes::settings::using(&st.settings.read().unwrap(), &id, &name);
    Ok(Json(remove(&st.providers, &id, &name, &in_use)?).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, ProviderStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
        s.add_from_template("gemini", None, None, Some("default-key-AAAA-1111".into()), Default::default(), None).unwrap();
        (dir, s)
    }

    #[test]
    fn the_answers_carry_names_and_never_a_key() {
        let (_d, s) = store();
        let out = add(&s, "gemini", &json!({"name": "work", "apiKey": "work-key-BBBB-2222"})).unwrap();
        assert_eq!(out, json!({"credentials": [{"name": "work", "hasKey": true}]}));
        assert_eq!(list(&s, "gemini").unwrap(), out);
        assert!(!out.to_string().contains("BBBB"));
        let row = s.masked().into_iter().find(|v| v["id"] == "gemini").unwrap();
        assert_eq!(row["credentials"], out["credentials"]);
    }

    #[test]
    fn refusals_say_why() {
        let (_d, s) = store();
        assert!(add(&s, "nope", &json!({"name": "a", "apiKey": "k"})).is_err());
        assert!(add(&s, "gemini", &json!({"name": "a b", "apiKey": "k"})).is_err());
        assert!(add(&s, "gemini", &json!({"name": "a"})).is_err(), "no key");
        add(&s, "gemini", &json!({"name": "work", "apiKey": "k"})).unwrap();
        assert!(add(&s, "gemini", &json!({"name": "work", "apiKey": "k"})).is_err(), "twice");
        let busy = remove(&s, "gemini", "work", &["main".into()]).unwrap_err();
        assert_eq!(busy.0, StatusCode::CONFLICT);
        assert!(busy.2.contains("main"), "{}", busy.2);
        assert_eq!(remove(&s, "gemini", "gone", &[]).unwrap_err().0, StatusCode::NOT_FOUND);
        assert_eq!(remove(&s, "gemini", "work", &[]).unwrap(), json!({"credentials": []}));
    }
}
