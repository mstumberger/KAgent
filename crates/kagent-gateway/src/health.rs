//! What the Gateway answers itself (remote.md section 8.2). No answer names a version, a setting or a program.

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::{Method, Response, StatusCode};
use serde_json::json;

use crate::answer::{answer, Refused};

pub const NOT_FOUND: Refused = Refused::new(StatusCode::NOT_FOUND, "not_found", "not found");

/// A path under `/gateway/`. `/gateway/version` and `/gateway/apk` come with the APK (`remote-app.md` section 6).
pub fn own(method: &Method, path: &str) -> Response<Full<Bytes>> {
    match (method, path) {
        (&Method::GET, "/gateway/health") => answer(StatusCode::OK, &json!({"ok": true})),
        _ => NOT_FOUND.response(),
    }
}
