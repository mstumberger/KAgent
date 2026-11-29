//! The door of the capture routes (extension.md section 4.1): the switch, the key, the extension's origin, CORS. One middleware for the
//! four routes; every other route of the daemon does not know a capture key at all (the bearer check compares with the API token).

use std::sync::Arc;
use std::time::SystemTime;

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::keys::KeyView;
use super::Capture;
use crate::server::HttpError;

pub const PAIR_PATH: &str = "/api/capture/pair";
/// What an extension's GET carries in place of `Origin` (extension.md section 4.1).
pub const ID_HEADER: &str = "x-kagent-extension";
const PREFIX: &str = "chrome-extension://";

/// The key behind a request that passed the door.
#[derive(Debug, Clone)]
pub struct Authed(pub KeyView);

/// The extension id of a request to `/pair` (its `Origin`, well formed).
#[derive(Debug, Clone)]
pub struct PairOrigin(pub String);

/// The id in `chrome-extension://<32 letters a-p>`, and nothing else after it.
pub fn extension_of(origin: &str) -> Option<&str> {
    let id = origin.strip_prefix(PREFIX)?;
    (id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))).then_some(id)
}

fn refuse(status: StatusCode, code: &'static str, message: &str) -> Response {
    HttpError(status, code, message.to_string()).into_response()
}

fn origin_of(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::ORIGIN).and_then(|v| v.to_str().ok())
}

fn bearer_of(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "))
}

/// `Access-Control-Allow-Origin` for one origin (never `*`), and `Vary`.
fn with_cors(mut res: Response, origin: &str) -> Response {
    if let Ok(v) = HeaderValue::from_str(origin) {
        res.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
        res.headers_mut().insert(header::VARY, HeaderValue::from_static("Origin"));
    }
    res
}

fn preflight(cap: &Capture, headers: &HeaderMap, path: &str) -> Response {
    let ok = origin_of(headers).and_then(extension_of).is_some_and(|id| path == PAIR_PATH || cap.keys.knows_extension(id));
    if !ok || !cap.enabled() {
        return refuse(StatusCode::FORBIDDEN, "origin_refused", "this origin may not use the capture API");
    }
    let mut res = StatusCode::NO_CONTENT.into_response();
    let h = res.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("authorization, content-type, x-kagent-extension"));
    h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, OPTIONS"));
    h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    with_cors(res, origin_of(headers).unwrap_or(""))
}

pub async fn capture_auth(State(cap): State<Arc<Capture>>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    if req.method() == Method::OPTIONS {
        return preflight(&cap, req.headers(), &path);
    }
    if !cap.enabled() {
        return refuse(StatusCode::FORBIDDEN, "disabled", "the browser extension is switched off in Settings -> Browser");
    }
    let origin = origin_of(req.headers()).map(str::to_string);
    if path == PAIR_PATH {
        // No key yet: the code is the credential. The origin still has to be an extension's.
        let Some(id) = origin.as_deref().and_then(extension_of).map(str::to_string) else {
            return refuse(StatusCode::FORBIDDEN, "origin_refused", "pairing is for an extension: Origin must be chrome-extension://<id>");
        };
        req.extensions_mut().insert(PairOrigin(id));
        return with_cors(next.run(req).await, origin.as_deref().unwrap_or(""));
    }
    let Some(key) = bearer_of(req.headers()).and_then(|t| cap.keys.authenticate(t, SystemTime::now())) else {
        return refuse(StatusCode::UNAUTHORIZED, "unauthorized", "missing or wrong capture key");
    };
    let expected = format!("{PREFIX}{}", key.extension_id);
    // A browser always sends `Origin` with a POST. Chrome sends none with an extension's own GET, so a GET may carry the extension's id in a
    // header instead: a page cannot send that header (a custom header needs a preflight, and a preflight is answered for the paired id only).
    // An `Origin` that is there must be the right one, header or not.
    let right = match origin.as_deref() {
        Some(o) => o == expected,
        None => req.method() == Method::GET && req.headers().get(ID_HEADER).and_then(|v| v.to_str().ok()) == Some(key.extension_id.as_str()),
    };
    if !right {
        return refuse(StatusCode::FORBIDDEN, "origin_refused", "this key is for another origin");
    }
    req.extensions_mut().insert(Authed(key));
    with_cors(next.run(req).await, &expected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_well_formed_extension_origin_has_an_id() {
        let id = "fgpnachakbdlgiicefchelmchkodhplg";
        assert_eq!(extension_of(&format!("chrome-extension://{id}")), Some(id));
        for bad in ["", "null", "https://example.com", "http://127.0.0.1:7878", "chrome-extension://", "chrome-extension://short", &format!("chrome-extension://{id}/"), &format!("chrome-extension://{id}x"), "chrome-extension://zzzznachakbdlgiicefchelmchkodhplg", &format!("moz-extension://{id}")] {
            assert_eq!(extension_of(bad), None, "{bad}");
        }
    }
}
