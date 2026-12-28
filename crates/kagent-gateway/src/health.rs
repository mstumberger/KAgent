//! What the Gateway answers itself (remote.md sections 8.2 and 8.5). No answer but `/gateway/version` names a version, and none a setting or a
//! program.

use hyper::{HeaderMap, Method, StatusCode};
use serde_json::json;

use crate::answer::{answer, Refused};
use crate::apk::Offer;
use crate::download::{apk, version, Own};
use crate::sessions::Presence;

pub const NOT_FOUND: Refused = Refused::new(StatusCode::NOT_FOUND, "not_found", "not found");

/// A path under `/gateway/`.
pub fn own(method: &Method, path: &str, headers: &HeaderMap, offer: &Offer, presence: &Presence) -> Own {
    match (method, path) {
        (&Method::GET, "/gateway/health") => answer(StatusCode::OK, &json!({"ok": true})).into(),
        (&Method::GET, "/gateway/version") => version(offer),
        (&Method::GET, "/gateway/apk") => apk(offer, headers, presence),
        _ => NOT_FOUND.response().into(),
    }
}
