//! The door for the Gateway key (remote.md sections 6.2 and 6.4): who the request is from, what its route allows a phone, and the audit
//! line. `server/door.rs` hands every request with a `gk_` value here, and nothing of it reaches a handler before this says yes.

use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use axum::body::Body;
use axum::extract::{MatchedPath, Request};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use kagent_core::audit::remote::{scope, RemoteOrigin};
use kagent_core::remote::step_up::Now;
use kagent_core::remote::wire::{is_device_id, is_short_id};
use serde_json::{json, Value};
use tokio::sync::watch;

use super::class::{self, Class};
use super::devices::Standing;
use super::{key, step_up, Remote};
use crate::server::{not_found, HttpError};

pub const DEVICE: &str = "x-kagent-device";
/// The one route a device that goes out is not cut off from.
const REVOKE: &str = "/api/remote/devices/{id}";
pub const REMOTE_SESSION: &str = "x-kagent-remote-session";
/// The most of a body that is read here, for the class of a settings patch or for a Step-up: the body limit of the API (api.md section 1).
pub(super) const BODY_BYTES: usize = 2 * 1024 * 1024;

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
pub(super) fn single<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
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
pub(super) fn pattern(route: &str) -> String {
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

    /// The Paired device behind a request of the Gateway, with how long it may be here.
    pub fn authenticate(&self, headers: &HeaderMap) -> Result<RemoteOrigin, Refusal> {
        let known = self.known(headers)?;
        let stay = self.stays.of(&known.device);
        // Read again with the stay in hand: a revoke in between is seen here, one after this ends the stay (`stays.rs`).
        Ok(RemoteOrigin { stay, ..self.known(headers)? })
    }

    /// Who the headers name. A Remote session that is missing or malformed is left out: it only names.
    fn known(&self, headers: &HeaderMap) -> Result<RemoteOrigin, Refusal> {
        self.authenticate_gateway(headers)?;
        let id = single(headers, DEVICE).filter(|id| is_device_id(id)).ok_or(Refusal::Unknown(None))?.to_string();
        match self.devices.standing(&id) {
            Standing::Paired { name } => {
                let remote_session = single(headers, REMOTE_SESSION).filter(|s| is_short_id(s, "rs_")).map(str::to_string);
                Ok(RemoteOrigin { device: id, name, remote_session, ..Default::default() })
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

    /// `work` for a request of `origin`; dropped, with `None`, when the device is out or every connection is cut before it is done.
    async fn while_here<F: Future>(&self, origin: &RemoteOrigin, cut: &mut watch::Receiver<()>, work: F) -> Option<F::Output> {
        tokio::select! {
            biased;
            () = origin.stay.over() => None,
            _ = cut.changed() => None,
            done = work => Some(done),
        }
    }

    /// The answer to a request whose device went out, or whose connections were cut, while it ran.
    fn out_now(&self, origin: &RemoteOrigin, route: &str) -> Response {
        let why = match self.devices.standing(&origin.device) {
            Standing::Revoked { .. } | Standing::Unknown => Refusal::Revoked { id: origin.device.clone(), name: origin.name.clone() },
            Standing::Paired { .. } if origin.stay.is_over() || !self.key.exists() => Refusal::Key,
            Standing::Paired { .. } => Refusal::Off,
        };
        self.note_refusal(&why, route);
        why.error().into_response()
    }

    /// The audit line of a refused request.
    pub(super) fn note_refusal(&self, refusal: &Refusal, route: &str) {
        let device = match refusal {
            Refusal::Unknown(Some(id)) => json!({"id": id}),
            Refusal::Unknown(None) => Value::Null,
            Refusal::Revoked { id, name } => json!({"id": id, "name": name}),
            Refusal::Key | Refusal::Off | Refusal::Browser => return self.note_quietly("refused", refusal.code(), Instant::now()),
        };
        self.note(json!({"event": "refused", "device": device, "route": pattern(route), "code": refusal.code()}));
    }

    fn note_class_refusal(&self, origin: &RemoteOrigin, method: &Method, route: &str, code: &str) {
        self.note(json!({"event": "refused", "device": {"id": origin.device, "name": origin.name}, "method": method.as_str(), "route": pattern(route), "code": code}));
    }

    fn note_request(&self, origin: &RemoteOrigin, method: &Method, route: &str, status: StatusCode) {
        if matches!(*method, Method::GET | Method::HEAD) {
            return;
        }
        self.note(json!({"event": "request", "device": {"id": origin.device, "name": origin.name}, "remoteSession": origin.remote_session, "method": method.as_str(), "route": pattern(route), "status": status.as_u16()}));
    }
}

/// One request with a Gateway key. `None` for `remote`: this daemon part has no remote access, so no key is in force.
pub async fn admit(remote: Option<&Arc<Remote>>, req: Request, next: Next) -> Response {
    let Some(remote) = remote else { return Refusal::Key.error().into_response() };
    let route = req.extensions().get::<MatchedPath>().map(|m| m.as_str().to_string());
    // Before the credentials are read: an end in between still ends this request.
    let mut cut = remote.cut();
    let origin = match remote.authenticate(req.headers()) {
        Ok(origin) => origin,
        Err(refusal) => {
            remote.note_refusal(&refusal, route.as_deref().unwrap_or("no route"));
            return refusal.error().into_response();
        }
    };
    // Answered here: were the matched route ever missing for a real route, no handler would run without a class.
    let Some(route) = route else { return not_found("no such route").into_response() };
    let method = req.method().clone();
    let (class, mut req) = match class::of(method.as_str(), &route) {
        Class::Body => match remote.while_here(&origin, &mut cut, read_class(&route, req)).await {
            Some(Ok(read)) => read,
            Some(Err(e)) => return e.into_response(),
            None => return remote.out_now(&origin, &route),
        },
        class => (class, req),
    };
    if let Class::Refused(what) = class {
        remote.note_class_refusal(&origin, &method, &route, "machine_only");
        if class::counts(what) {
            remote.device_failed(&origin, Utc::now()).await;
        }
        return forbidden("machine_only", format!("at the machine only: {what}")).into_response();
    }
    let mut given = false;
    if req.headers().contains_key(step_up::HEADER) {
        if let Some(seconds) = remote.slowed(&origin.device, Utc::now()) {
            remote.note_request(&origin, &method, &route, StatusCode::TOO_MANY_REQUESTS);
            return slow_down(seconds);
        }
        // Whatever the class: a Step-up that is wrong is refused also where none is needed.
        match remote.while_here(&origin, &mut cut, remote.step_up(&origin, &route, req, Now::read())).await {
            None => return remote.out_now(&origin, &route),
            Some(Err(why)) => {
                let refused = why.error();
                remote.note_request(&origin, &method, &route, refused.0);
                if matches!(why, step_up::Refused::Wrong(wrong) if wrong.counts()) {
                    remote.device_failed(&origin, Utc::now()).await;
                }
                return refused.into_response();
            }
            Some(Ok((checked, proof))) => {
                remote.step_up_accepted(&origin.device);
                req = checked;
                // For the broker, which compares it with the card again (`api::resolve_approval`).
                req.extensions_mut().insert(proof);
                given = true;
            }
        }
    } else if class == Class::StepUp {
        remote.note_request(&origin, &method, &route, StatusCode::FORBIDDEN);
        return step_up_required().into_response();
    }
    req.extensions_mut().insert(origin.clone());
    let handler = scope(Some(RemoteOrigin { step_up: given, ..origin.clone() }), next.run(req));
    let res = if (&method, route.as_str()) == (&Method::DELETE, REVOKE) {
        // A device may revoke itself, and gets its answer. Whether it may still ask is judged with the change (`revoke.rs`).
        handler.await
    } else {
        // Held until the handler is done or dropped: a revoke waits for that.
        let Some(_running) = remote.stays.enter(&origin.device, &origin.stay) else { return remote.out_now(&origin, &route) };
        match remote.while_here(&origin, &mut cut, handler).await {
            Some(res) => res,
            None => return remote.out_now(&origin, &route),
        }
    };
    remote.note_request(&origin, &method, &route, res.status());
    res
}

/// Too many failures in a row: a Step-up waits (section 8.4).
pub(super) fn slow_down(seconds: u64) -> Response {
    let error = HttpError(StatusCode::TOO_MANY_REQUESTS, "slow_down", format!("too many refused requests: try again in {seconds} s"));
    ([(header::RETRY_AFTER, seconds.to_string())], error).into_response()
}

pub fn step_up_required() -> HttpError {
    forbidden("step_up_required", "this needs your fingerprint or PIN on the phone".into())
}

pub(super) fn body_refused() -> HttpError {
    HttpError(StatusCode::PAYLOAD_TOO_LARGE, "invalid_input", "the body is too large or was cut off".into())
}

/// The class of a request that its body decides, and the request with the same bytes.
async fn read_class(route: &str, req: Request) -> Result<(Class, Request), HttpError> {
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, BODY_BYTES).await.map_err(|_| body_refused())?;
    Ok((class::of_body(route, &bytes), Request::from_parts(parts, Body::from(bytes))))
}

/// In front of a route that takes no bearer value and is still not a phone's: the OAuth callback of the calendar (section 6.4).
pub async fn machine_only(req: Request, next: Next) -> Response {
    if presents_key(req.headers()) {
        return forbidden("machine_only", "at the machine only: a sign-in that comes back to this machine".into()).into_response();
    }
    next.run(req).await
}
