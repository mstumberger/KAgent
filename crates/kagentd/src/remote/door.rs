//! The door for the Gateway key (remote.md sections 6.2 and 6.4): who the request is from, what its route allows a phone, and the audit
//! line. `server/door.rs` hands every request with a `gk_` value here, and nothing of it reaches a handler before this says yes.

use std::sync::Arc;
use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use kagent_core::audit::remote::RemoteOrigin;
use serde_json::{json, Value};

use super::devices::{is_id, is_short_id, Standing};
use super::{key, Remote};
use crate::server::{not_found, HttpError};

pub const DEVICE: &str = "x-kagent-device";
pub const REMOTE_SESSION: &str = "x-kagent-remote-session";
/// Why a request with a Gateway key goes no further.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Key,
    Off,
    /// The app is no browser.
    Browser,
    /// The id, when it looks like one: anything else is not written down.
    Unknown(Option<String>),
    Revoked { id: String, name: String },
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Key => "gateway_key_refused",
            Self::Off => "remote_off",
            Self::Browser => "forbidden",
            Self::Unknown(_) => "unknown_device",
            Self::Revoked { .. } => "device_revoked",
        }
    }

    pub fn error(&self) -> HttpError {
        let message = match self {
            Self::Key => "this Gateway key is not the one in force",
            Self::Off => "remote access is off",
            Self::Browser => "the Gateway key is not for a browser",
            Self::Unknown(_) => "this device is not paired",
            Self::Revoked { .. } => "this device was revoked",
        };
        let status = if *self == Self::Key { StatusCode::UNAUTHORIZED } else { StatusCode::FORBIDDEN };
        HttpError(status, self.code(), message.into())
    }
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")
}

/// A request that presents a Gateway key, a wrong one too.
pub fn presents_key(headers: &HeaderMap) -> bool {
    bearer(headers).is_some_and(|t| t.starts_with(key::PREFIX))
}

/// The value of a header that is there exactly once.
fn single<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut all = headers.get_all(name).iter();
    let first = all.next()?;
    if all.next().is_some() {
        return None;
    }
    first.to_str().ok()
}

fn forbidden(code: &'static str, message: String) -> HttpError {
    HttpError(StatusCode::FORBIDDEN, code, message)
}

/// `/api/tasks/{id}` as the audit log writes it: `/api/tasks/:id`.
fn pattern(route: &str) -> String {
    route.replace('{', ":").replace('}', "")
}

impl Remote {
    /// The Gateway itself: the key in force, a mode that is on, no browser.
    pub fn authenticate_gateway(&self, headers: &HeaderMap) -> Result<(), Refusal> {
        if !bearer(headers).is_some_and(|t| self.key.matches(t)) {
            Err(Refusal::Key)
        } else if !self.is_on() {
            Err(Refusal::Off)
        } else if headers.contains_key(header::ORIGIN) {
            Err(Refusal::Browser)
        } else {
            Ok(())
        }
    }

    /// The Paired device behind a request of the Gateway. A Remote session that is missing or malformed is left out: it only names.
    pub fn authenticate(&self, headers: &HeaderMap) -> Result<RemoteOrigin, Refusal> {
        self.authenticate_gateway(headers)?;
        let id = single(headers, DEVICE).filter(|id| is_id(id)).ok_or(Refusal::Unknown(None))?.to_string();
        match self.devices.standing(&id) {
            Standing::Paired { name } => {
                let remote_session = single(headers, REMOTE_SESSION).filter(|s| is_short_id(s, "rs_")).map(str::to_string);
                Ok(RemoteOrigin { device: id, name, remote_session })
            }
            Standing::Revoked { name } => Err(Refusal::Revoked { id, name }),
            Standing::Unknown => Err(Refusal::Unknown(Some(id))),
        }
    }

    /// `authenticate` for a socket, which has no bearer check of its own: `None` for a request without a Gateway key.
    pub fn authenticate_socket(&self, headers: &HeaderMap, route: &str) -> Result<Option<RemoteOrigin>, HttpError> {
        if !presents_key(headers) {
            return Ok(None);
        }
        self.authenticate(headers).map(Some).map_err(|r| {
            self.note_refusal(&r, route);
            r.error()
        })
    }

    /// The audit line of a refused request.
    pub(super) fn note_refusal(&self, refusal: &Refusal, route: &str) {
        let device = match refusal {
            Refusal::Unknown(Some(id)) => json!({"id": id}),
            Refusal::Unknown(None) => Value::Null,
            Refusal::Revoked { id, name } => json!({"id": id, "name": name}),
            Refusal::Key | Refusal::Off | Refusal::Browser => return self.note_quietly(refusal.code(), Instant::now()),
        };
        self.note(json!({"event": "refused", "device": device, "route": pattern(route), "code": refusal.code()}));
    }

    fn note_class_refusal(&self, origin: &RemoteOrigin, method: &Method, route: &str, code: &str) {
        self.note(json!({"event": "refused", "device": {"id": origin.device, "name": origin.name}, "method": method.as_str(), "route": pattern(route), "code": code}));
    }
}

/// One request with a Gateway key: who it is from is known here. What a phone may do is not decided yet, so every route is refused.
pub async fn admit(remote: Option<&Arc<Remote>>, req: Request, _next: Next) -> Response {
    let Some(remote) = remote else { return Refusal::Key.error().into_response() };
    let route = req.extensions().get::<MatchedPath>().map(|m| m.as_str().to_string());
    let origin = match remote.authenticate(req.headers()) {
        Ok(origin) => origin,
        Err(refusal) => {
            remote.note_refusal(&refusal, route.as_deref().unwrap_or("no route"));
            return refusal.error().into_response();
        }
    };
    let Some(route) = route else { return not_found("no such route").into_response() };
    remote.note_class_refusal(&origin, req.method(), &route, "machine_only");
    forbidden("machine_only", "at the machine only: this route is not open to a phone".into()).into_response()
}
