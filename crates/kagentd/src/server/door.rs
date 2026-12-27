//! The doors of the HTTP server: the token compare, the error body, the Host check, the page's cache and framing headers, the bearer
//! check of the API and its 404, the page fallback. Moved from server.rs (the route table and its layer order stay there).

use std::sync::Arc;

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::Router;
use serde_json::json;

use crate::remote::Remote;

/// Constant-time token compare (no early exit on mismatch).
pub fn token_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn error_body(code: &str, message: impl Into<String>) -> String {
    json!({"error": {"code": code, "message": message.into()}}).to_string()
}

#[derive(Debug)]
pub struct HttpError(pub StatusCode, pub &'static str, pub String);

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        (
            self.0,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            error_body(self.1, self.2),
        )
            .into_response()
    }
}

pub type ApiResult<T> = Result<T, HttpError>;

pub fn bad_request(msg: impl Into<String>) -> HttpError {
    HttpError(StatusCode::BAD_REQUEST, "invalid_input", msg.into())
}
pub fn not_found(msg: impl Into<String>) -> HttpError {
    HttpError(StatusCode::NOT_FOUND, "not_found", msg.into())
}

pub(super) async fn host_check(req: Request, next: Next) -> Response {
    kagent_core::idle::activity_for_path(req.uri().path());
    let ok = req
        .headers()
        .get(axum::http::header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| h == format!("127.0.0.1:{0}", crate::paths::port()) || h == format!("localhost:{0}", crate::paths::port()));
    if !ok {
        return (
            StatusCode::MISDIRECTED_REQUEST,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            error_body("misdirected", format!("Host header must be 127.0.0.1:{0} or localhost:{0}", crate::paths::port())),
        )
            .into_response();
    }
    next.run(req).await
}

/// How long a browser may keep a file of the page (`web/dist`). Build output under `/assets/` has its content's hash in
/// its name and never changes; everything else (the page itself) is checked with the server on every load, so a new
/// build is seen at the next reload. Without this the window kept showing the page of the build before.
pub(crate) fn page_cache_control(path: &str) -> Option<&'static str> {
    if ["/api/", "/ws", "/live"].iter().any(|p| path.starts_with(p)) {
        return None;
    }
    Some(if path.starts_with("/assets/") { "public, max-age=31536000, immutable" } else { "no-cache" })
}

/// KAgent's pages are never inside another page's frame: a page that frames KAgent's could lay its own content over a button of it
/// (time-tracker.md section 13.7). The window, the widget and the browser show it as the top page; a widget of the page is a `srcdoc` frame,
/// which `frame-ancestors` does not govern.
pub(crate) const NO_FRAMING: &str = "frame-ancestors 'none'";

async fn page_cache(req: Request, next: Next) -> Response {
    let rule = page_cache_control(req.uri().path());
    let mut res = next.run(req).await;
    if let Some(rule) = rule {
        res.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static(rule));
    }
    res.headers_mut().insert(axum::http::header::CONTENT_SECURITY_POLICY, axum::http::HeaderValue::from_static(NO_FRAMING));
    res
}

/// The bearer check of every `/api` route. Only the daemon's own token passes it: a capture key (`capture/`) is not that token.
/// With remote access the Gateway key and a Paired device pass too, to what a phone may do (remote.md section 6).
pub fn guard_api<S: Clone + Send + Sync + 'static>(routes: Router<S>, guard: impl Into<Guard>) -> Router<S> {
    routes.layer(middleware::from_fn_with_state(guard.into(), bearer_auth))
}

/// What the bearer check compares with.
#[derive(Clone)]
pub struct Guard {
    own: Arc<String>,
    /// `None`: no Gateway key is ever in force.
    remote: Option<Arc<Remote>>,
}

impl From<Arc<String>> for Guard {
    fn from(own: Arc<String>) -> Self {
        Self { own, remote: None }
    }
}

impl From<(Arc<String>, Arc<Remote>)> for Guard {
    fn from((own, remote): (Arc<String>, Arc<Remote>)) -> Self {
        Self { own, remote: Some(remote) }
    }
}

async fn bearer_auth(axum::extract::State(Guard { own, remote }): axum::extract::State<Guard>, req: Request, next: Next) -> Response {
    let token = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "));
    match token {
        Some(t) if token_eq(t, &own) => next.run(req).await,
        // The Gateway key (remote.md section 6.2): never the owner, always a Paired device.
        Some(t) if t.starts_with(crate::remote::key::PREFIX) => crate::remote::door::admit(remote.as_ref(), req, next).await,
        // An agent token (`at_...`) is a real token of the daemon, for `/api/agent/*` only: here it is refused as such, not as unknown.
        Some(t) if t.starts_with("at_") => (
            StatusCode::FORBIDDEN,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            error_body("forbidden", "an agent token is for /api/agent/* only; this route is the owner's"),
        )
            .into_response(),
        _ => (
            StatusCode::UNAUTHORIZED,
            [(axum::http::header::CONTENT_TYPE, "application/json")],
            error_body("unauthorized", "missing or wrong bearer token"),
        )
            .into_response(),
    }
}

/// `{"error": {"code": "not_found"}}` for a path under `/api/` that no route has.
pub(super) async fn api_not_found(req: Request) -> HttpError {
    not_found(format!("no such route: {} {}", req.method(), req.uri().path()))
}

/// The page: every path that is not a file of `dist` answers with its `index.html`, so `/settings/models` and
/// `/tickets/KA-1` open the window at that place (shell.md section 7).
pub(super) fn with_web<S: Clone + Send + Sync + 'static>(app: Router<S>, dist: &std::path::Path) -> Router<S> {
    let index = dist.join("index.html");
    let serve_dir = tower_http::services::ServeDir::new(dist).fallback(tower_http::services::ServeFile::new(index));
    app.fallback_service(serve_dir).layer(middleware::from_fn(page_cache))
}
