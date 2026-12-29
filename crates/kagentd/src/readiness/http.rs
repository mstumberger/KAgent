//! The owner's routes of the watches (pr-readiness.md section 8, api.md section 33). Owner token only: they are in the API table of
//! `server.rs`, so an agent token gets 403 and the route walk lists them. A watch starts only here, from the owner's click, and only for
//! a pull request of the branch KAgent itself pushed; the checks run in the order of section 4 and each refusal says why.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use kagent_core::workflow::push_step::PushState;
use kagent_core::workflow::{forge, Run};
use serde::Deserialize;
use serde_json::Value;

use super::gh::{PrNumber, Repo, HOST};
use super::store::Watch;
use super::view::watch_json;
use super::{CheckError, NewWatch, Readiness};
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StartBody {
    pr: String,
}

fn conflict(msg: impl Into<String>) -> HttpError {
    HttpError(StatusCode::CONFLICT, "conflict", msg.into())
}

/// The number the owner typed: digits only, or exactly `https://github.com/<owner>/<name>/pull/<digits>` of the push record's own
/// repository (owner and name compared without regard to case). Nothing else: no space, query, fragment, `/files` or other host.
pub fn pr_number(input: &str, repo: &Repo) -> Result<PrNumber, String> {
    let Some(rest) = input.strip_prefix("https://github.com/") else {
        return PrNumber::parse(input).map_err(|_| "type the pull request's number (digits only) or its link, https://github.com/<owner>/<name>/pull/<number>".to_string());
    };
    let parts: Vec<&str> = rest.split('/').collect();
    match parts.as_slice() {
        [owner, name, "pull", n] if owner.eq_ignore_ascii_case(repo.owner()) && name.eq_ignore_ascii_case(repo.name()) => PrNumber::parse(n),
        [_, _, "pull", _] => Err(format!("that link is not a pull request of {}", repo.shown())),
        _ => Err("the link must be exactly https://github.com/<owner>/<name>/pull/<number>".to_string()),
    }
}

/// The checks of section 4 after the setting and the run: the push record of the task decides the repository and the branch.
pub fn new_watch(run: &Run, task: &str, body: &Value) -> Result<NewWatch, HttpError> {
    let entry = run.pushes.iter().find(|e| e.task == task).ok_or_else(|| not_found(format!("run {} has no push of task {task}", run.id)))?;
    if entry.state != PushState::Pushed {
        return Err(conflict("only a pushed task's pull request can be watched: push it first"));
    }
    let facts = entry.facts.as_ref().ok_or_else(|| conflict("the push record has no facts to check the pull request against"))?;
    if !forge::plain_branch(&facts.branch) {
        return Err(conflict("the pushed branch name is not one KAgent watches"));
    }
    if facts.host != HOST {
        return Err(conflict("only pull requests on github.com are watched"));
    }
    let repo = Repo::from_push_path(&facts.path).map_err(|e| conflict(format!("the pushed repository cannot be watched: {e}")))?;
    let b: StartBody = serde_json::from_value(body.clone()).map_err(|e| bad_request(format!("expected {{pr: the number or the link}}: {e}")))?;
    let number = pr_number(&b.pr, &repo).map_err(bad_request)?;
    Ok(NewWatch { run: run.id.clone(), run_title: run.title.clone(), task: task.to_string(), repo, number, branch: facts.branch.clone(), pushed: entry.pushed.clone() })
}

fn off() -> HttpError {
    conflict("watching pull requests is off: the owner turns it on in Settings -> Workflows -> Publishing")
}

/// `POST /api/runs/{id}/pulls/{task}/watch {pr}`.
pub fn start(r: &Readiness, run: Option<Run>, id: &str, task: &str, body: &Value) -> Result<Watch, HttpError> {
    if !r.enabled() {
        return Err(off());
    }
    let run = run.ok_or_else(|| not_found(format!("no run '{id}'")))?;
    r.start_watch(new_watch(&run, task, body)?).map_err(|e| conflict(e.words()))
}

/// `POST /api/runs/{id}/pulls/{task}/watch/check`: the watch is due at once (429 with the time when it was read a moment ago or the
/// hour's calls are used).
pub fn check(r: &Readiness, id: &str, task: &str) -> Result<Watch, HttpError> {
    if !r.enabled() {
        return Err(off());
    }
    r.check_now(id, task).map_err(|e| match e {
        CheckError::NoWatch => not_found(format!("task {task} of run {id} is not watched")),
        CheckError::Wait(s) => HttpError(StatusCode::TOO_MANY_REQUESTS, "rate_limited", format!("it was read a moment ago: try again in {s} seconds")),
        CheckError::Cap(t) => HttpError(StatusCode::TOO_MANY_REQUESTS, "rate_limited", format!("the hour's {} calls to GitHub are used: free again at {}", super::poll::MAX_CALLS_PER_HOUR, t.format("%H:%M UTC"))),
    })
}

/// `DELETE /api/runs/{id}/pulls/{task}/watch`.
pub fn stop(r: &Readiness, id: &str, task: &str) -> Result<Watch, HttpError> {
    r.stop(id, task).ok_or_else(|| not_found(format!("task {task} of run {id} is not watched")))
}

fn redacted(st: &AppState, value: Value) -> Response {
    let text = crate::runs::http::redact_text(st.services.redact.read().unwrap().as_ref(), &value);
    (StatusCode::OK, [(axum::http::header::CONTENT_TYPE, "application/json")], text).into_response()
}

pub async fn get(State(st): State<Arc<AppState>>) -> Response {
    redacted(&st, st.readiness.overview())
}

pub async fn post_watch(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>, axum::Json(body): axum::Json<Value>) -> ApiResult<Response> {
    let w = start(&st.readiness, st.runs.engine.get(&id), &id, &task, &body)?;
    Ok(redacted(&st, watch_json(&w)))
}

pub async fn post_check(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>) -> ApiResult<Response> {
    let w = check(&st.readiness, &id, &task)?;
    Ok(redacted(&st, watch_json(&w)))
}

pub async fn delete_watch(State(st): State<Arc<AppState>>, Path((id, task)): Path<(String, String)>) -> ApiResult<Response> {
    let w = stop(&st.readiness, &id, &task)?;
    Ok(redacted(&st, watch_json(&w)))
}
