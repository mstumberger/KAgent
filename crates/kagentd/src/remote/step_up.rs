//! Step-up in the daemon (remote.md sections 9.3 and 9.4): the challenges, in memory only, and the check of a request that carries one.
//! SECURITY: a challenge is taken out before anything of it is judged, so every try uses it up; the bytes that are hashed are the bytes the
//! handler gets; the signature is checked in `kagent_core::remote::step_up`, which alone makes a proof.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::{OriginalUri, Request};
use axum::http::{Method, StatusCode};
use kagent_core::audit::remote::RemoteOrigin;
use kagent_core::permission::PermissionBroker;
use kagent_core::remote::step_up::{is_sha256, sha256, Allow, Challenge, Now, Presented, StepUpProof, Subject, Wrong, VALID};
use serde::Deserialize;
use serde_json::{json, Value};

pub use kagent_core::remote::step_up::HEADER;

use super::devices::Standing;
use super::door::{pattern, single, BODY_BYTES};
use super::revoke::Whose;
use super::{class, Remote};
use crate::server::{bad_request, not_found, token_eq, ApiResult, HttpError};

/// Challenges of one device that wait for their answer: one more drops its oldest.
const MOST_WAITING: usize = 8;
/// The one route an approval is answered at.
const APPROVAL: &str = "/api/approvals/{id}";

/// The challenges that were given and not used, the oldest first. One that is over stays until it is pushed out: its answer is "too late",
/// not "unknown", which would count as a failure.
#[derive(Default)]
pub struct Challenges(Mutex<VecDeque<Challenge>>);

impl Challenges {
    pub(super) fn add(&self, new: Challenge) {
        let mut all = self.0.lock().unwrap();
        if all.iter().filter(|c| c.device == new.device).count() >= MOST_WAITING {
            let oldest = all.iter().position(|c| c.device == new.device);
            oldest.and_then(|at| all.remove(at));
        }
        all.push_back(new);
    }

    fn take(&self, id: &str) -> Option<Challenge> {
        let mut all = self.0.lock().unwrap();
        let at = all.iter().position(|c| token_eq(&c.id, id))?;
        all.remove(at)
    }

    pub fn forget(&self, whose: &Whose) {
        self.0.lock().unwrap().retain(|c| match whose {
            Whose::Device(id) => c.device != *id,
            Whose::Every => false,
        });
    }
}

/// The body of `POST /api/remote/step-up/challenge`.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Ask {
    Approval { request_id: String, decision: Allow },
    Request { method: String, target: String, body_sha256: String },
}

/// Why a request with a Step-up goes no further.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Wrong(Wrong),
    /// The body is too large or was cut off: nothing to compare.
    Body,
}

impl From<Wrong> for Refused {
    fn from(why: Wrong) -> Self {
        Self::Wrong(why)
    }
}

impl Refused {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Wrong(why) => why.code(),
            Self::Body => "invalid_input",
        }
    }

    pub fn error(&self) -> HttpError {
        match self {
            Self::Wrong(why) => HttpError(StatusCode::FORBIDDEN, why.code(), why.message().into()),
            Self::Body => super::door::body_refused(),
        }
    }
}

/// What the audit line of a check says it was for.
struct About {
    subject: String,
    /// The card's tool and what was shown of it. The hash of a body is not written down: a short secret in it could be guessed from that.
    card: Option<(Option<String>, String)>,
}

impl Remote {
    /// The cards a Step-up is for. Before this is set none waits.
    pub fn answers_cards_of(&self, broker: Arc<PermissionBroker>) {
        let _ = self.cards.set(broker);
    }

    /// Ask `who` to confirm one thing.
    pub(super) fn challenge(&self, ask: Ask, who: &RemoteOrigin, now: Now) -> ApiResult<Value> {
        let (subject, digest, content) = match ask {
            Ask::Approval { request_id, decision } => {
                let cards = self.cards.get();
                let Some(content) = cards.and_then(|c| c.content(&request_id)) else { return Err(not_found("approval already resolved or expired")) };
                if !cards.is_some_and(|c| c.step_up_needed(&request_id, &decision.decision())) {
                    return Err(bad_request("this answer needs no confirmation on the phone"));
                }
                (Subject::Approval { request_id, decision }, sha256(content.as_bytes()), content)
            }
            Ask::Request { method, target, body_sha256 } => {
                if !is_sha256(&body_sha256) {
                    return Err(bad_request("bodySha256 is a SHA-256 in lower case hex"));
                }
                if !class::may_need_step_up(&method, &target) {
                    return Err(bad_request("this request needs no confirmation on the phone"));
                }
                (Subject::Request { method, target }, body_sha256, String::new())
            }
        };
        let failed = |why: String| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", why);
        let machine = self.devices.machine().map_err(failed)?;
        if !subject.is_clean() {
            return Err(bad_request("the method or the target is malformed"));
        }
        let made = Challenge::new(subject, digest, who, now).ok_or_else(|| failed("no challenge could be made".into()))?;
        let answer = json!({"challengeId": made.id, "content": content, "statement": made.statement(&machine), "expiresAt": made.expires()});
        self.challenges.add(made);
        Ok(answer)
    }

    /// The Step-up a request carries: the request with the same bytes and the proof, or why not. The audit line is written here.
    pub(super) async fn step_up(&self, who: &RemoteOrigin, route: &str, req: Request, now: Now) -> Result<(Request, StepUpProof), Refused> {
        let mut about = About { subject: format!("{} {}", req.method(), pattern(route)), card: None };
        let checked = self.check(who, route, req, now, &mut about).await;
        let mut line = json!({"event": "stepUp", "device": {"id": who.device, "name": who.name}, "remoteSession": who.remote_session, "given": checked.is_ok(), "subject": about.subject});
        if let Some((tool, digest)) = about.card {
            line["tool"] = json!(tool);
            line["digest"] = json!(digest);
        }
        if let Err(why) = &checked {
            line["code"] = json!(why.code());
        }
        self.note(line);
        checked
    }

    /// The steps of section 9.4, in their order.
    async fn check(&self, who: &RemoteOrigin, route: &str, req: Request, now: Now, about: &mut About) -> Result<(Request, StepUpProof), Refused> {
        let header = single(req.headers(), HEADER).ok_or(Wrong::Unknown)?.to_string();
        let shown = Presented::read(&header).ok_or(Wrong::Unknown)?;
        let challenge = self.challenges.take(shown.id).filter(|c| c.is_for(who)).ok_or(Wrong::Unknown)?;
        if let Subject::Approval { request_id, .. } = &challenge.subject {
            *about = About { subject: request_id.clone(), card: Some((self.cards.get().and_then(|c| c.tool_of(request_id)), challenge.digest().to_string())) };
        }
        if challenge.is_over(now) {
            return Err(Wrong::Expired.into());
        }
        // As it was sent: the router cuts `/api` off the other one.
        let target = req.extensions().get::<OriginalUri>().and_then(|uri| uri.path_and_query()).map(|p| p.as_str().to_string()).ok_or(Wrong::Mismatch)?;
        let method = req.method().clone();
        let fits = match &challenge.subject {
            Subject::Request { method: asked, target: to } => *asked == method.as_str() && *to == target,
            Subject::Approval { request_id, .. } => method == Method::POST && route == APPROVAL && target == format!("/api/approvals/{request_id}"),
        };
        if !fits {
            return Err(Wrong::Mismatch.into());
        }
        let (parts, body) = req.into_parts();
        // A body that dribbles in makes no challenge live longer.
        let read = tokio::time::timeout(VALID, axum::body::to_bytes(body, BODY_BYTES)).await.map_err(|_| Wrong::Expired)?;
        let bytes = read.map_err(|_| Refused::Body)?;
        let (subject, digest) = match &challenge.subject {
            Subject::Request { .. } => (Subject::Request { method: method.to_string(), target }, sha256(&bytes)),
            Subject::Approval { request_id, .. } => {
                let decision = decision(&bytes).ok_or(Wrong::Mismatch)?;
                // The card as it waits now. One that was answered meanwhile has none: the handler answers 404, as it does the window.
                let now = self.cards.get().and_then(|c| c.content(request_id)).map(|c| sha256(c.as_bytes()));
                (Subject::Approval { request_id: request_id.clone(), decision }, now.unwrap_or_else(|| challenge.digest().to_string()))
            }
        };
        let machine = self.devices.machine().map_err(|_| Wrong::Unknown)?;
        let key = self.step_up_key(&who.device).ok_or(Wrong::Unknown)?;
        let proof = challenge.proves(&machine, &subject, &digest, &key, shown)?;
        Ok((Request::from_parts(parts, Body::from(bytes)), proof))
    }

    /// The Step-up key of a device that is Paired now.
    fn step_up_key(&self, device: &str) -> Option<String> {
        if !matches!(self.devices.standing(device), Standing::Paired { .. }) {
            return None;
        }
        self.devices.all().into_iter().find(|d| d.id == device).map(|d| d.step_up_key)
    }
}

/// The decision of an answer to a card, read with the parser of the handler (`api::resolve_approval`), so both see the same one.
fn decision(body: &Bytes) -> Option<Allow> {
    let body: Value = serde_json::from_slice(body).ok()?;
    Allow::deserialize(body.get("decision")?).ok()
}
