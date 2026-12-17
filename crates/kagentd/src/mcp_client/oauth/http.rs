//! The routes of the sign-in (mcp-client.md section 9.11, api.md section 14): start (the confirmation, the client form or the address
//! for the browser), the client typed by hand, wait, cancel, sign out. The owner's token only, like every `/api` route: an agent token is
//! 403 there, and no tool of the agent reaches them.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::discover::Approve;
use super::flow::Start;
use crate::server::{bad_request, not_found, ApiResult};
use crate::AppState;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApproveBody {
    pub origins: Vec<String>,
    #[serde(default)]
    pub local: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartBody {
    #[serde(default)]
    pub approve: Option<ApproveBody>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClientBody {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaitBody {
    #[serde(default)]
    pub seconds: Option<u64>,
}

/// The longest one wait holds the request.
pub const MAX_WAIT: u64 = 100;

fn known(st: &AppState, name: &str) -> ApiResult<()> {
    match st.mcp.server_config(name) {
        Some(_) => Ok(()),
        None => Err(not_found(format!("no MCP server '{name}'"))),
    }
}

/// The answer of a start, as the page and `kagent mcp login` read it.
pub fn start_json(s: &Start) -> Value {
    match s {
        Start::Confirm(c) => json!({"step": "confirm", "sentence": c.sentence, "mcpOrigin": c.mcp_origin, "origins": c.origins, "authOrigin": c.auth_origin,
            "tokenOrigin": c.token_origin, "scopes": c.scopes, "localHosts": c.local_hosts}),
        Start::Client { redirect, auth_origin } => json!({"step": "client", "redirect": redirect, "authOrigin": auth_origin}),
        Start::Browser { url, ends_at } => json!({"step": "browser", "url": url, "endsAt": ends_at}),
    }
}

pub async fn start(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: StartBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{approve?: {{origins, local?}}}}: {e}")))?;
    known(&st, &name)?;
    let approve = b.approve.map(|a| Approve { origins: a.origins, local: a.local });
    let s = st.mcp.oauth_start(&name, approve).await.map_err(|e| bad_request(st.mcp.redact(&e)))?;
    Ok(Json(start_json(&s)).into_response())
}

pub async fn client(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: ClientBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{clientId, clientSecret?}}: {e}")))?;
    known(&st, &name)?;
    st.mcp.oauth_client(&name, &b.client_id, b.client_secret.as_deref()).await.map_err(|e| bad_request(st.mcp.redact(&e)))?;
    Ok(Json(json!({"ok": true})).into_response())
}

pub async fn wait(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: WaitBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{seconds?}}: {e}")))?;
    known(&st, &name)?;
    let max = Duration::from_secs(b.seconds.unwrap_or(30).min(MAX_WAIT));
    let answer = match st.mcp.oauth_wait(&name, max).await {
        Ok(Some(end)) => json!({"state": end.word(), "error": end.note().map(|n| st.mcp.redact(&n))}),
        Ok(None) => json!({"state": "waiting", "error": null}),
        Err(_) => json!({"state": "none", "error": null}),
    };
    Ok(Json(answer).into_response())
}

pub async fn cancel(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    known(&st, &name)?;
    Ok(Json(json!({"cancelled": st.mcp.oauth_cancel(&name)})).into_response())
}

pub async fn logout(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    known(&st, &name)?;
    st.mcp.oauth_logout(&name).await.map_err(|e| bad_request(st.mcp.redact(&e)))?;
    Ok(Json(st.mcp.view()).into_response())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::routing::post;
    use axum::Router;

    /// The paths of the sign-in sit in the API that `guard_api` wraps (server.rs): an agent token is refused there as such.
    pub const PATHS: [&str; 5] = ["/mcp/servers/{name}/oauth/start", "/mcp/servers/{name}/oauth/client", "/mcp/servers/{name}/oauth/wait", "/mcp/servers/{name}/oauth/cancel", "/mcp/servers/{name}/oauth/logout"];

    #[tokio::test]
    async fn an_agent_token_is_403_on_every_route_of_the_sign_in_and_none_is_401_free() {
        let mut routes: Router = Router::new();
        for p in PATHS {
            routes = routes.route(p, post(|| async { "ran" }));
        }
        let app = Router::new().nest("/api", crate::server::guard_api(routes, Arc::new("owner-token-0123".to_string())));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::new();
        for p in PATHS {
            let url = format!("{base}/api{}", p.replace("{name}", "gozd"));
            let agent = http.post(&url).bearer_auth("at_aaaaaaaaaaaaaaaaaaaaaaaa").send().await.unwrap();
            assert_eq!(agent.status().as_u16(), 403, "{p}");
            assert_eq!(http.post(&url).send().await.unwrap().status().as_u16(), 401, "{p}: no token");
            let owner = http.post(&url).bearer_auth("owner-token-0123").send().await.unwrap();
            assert_eq!((owner.status().as_u16(), owner.text().await.unwrap()), (200, "ran".to_string()), "{p}");
        }
        let routes = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/server.rs")).unwrap();
        let api = &routes[routes.find("let api_routes").unwrap()..routes.find("let api_routes = guard_api").unwrap()];
        for p in PATHS {
            assert!(api.contains(&format!("\"{p}\"")), "{p} is one of the guarded API routes");
        }
        server.abort();
    }
}
