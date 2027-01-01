//! The routes under `/api/sessions/:id/research` (research.md section 7): the owner's own starts, the list, a report, Stop.

use std::sync::Arc;

use axum::extract::{Path, State as St};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::research::Depth;
use kagent_providers::price::{format_micro, parse_micro};
use serde::Deserialize;
use serde_json::{json, Value};

use super::store::{By, Record};
use super::{cost_of, Ask, NoStart, Research};
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

const SHAPE: &str = "expected {question: 1 to 1000 characters, depth?: quick, normal or thorough, sites?: [host], without?: [host], maxCost?: an amount like \"0.50\"}";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Body {
    question: String,
    depth: Option<Depth>,
    #[serde(default)]
    sites: Vec<String>,
    #[serde(default)]
    without: Vec<String>,
    max_cost: Option<String>,
}

fn refused(e: NoStart) -> HttpError {
    match e {
        NoStart::Bad(why) => bad_request(why),
        NoStart::Gone => not_found("no such conversation or research"),
        NoStart::Conflict(why) => HttpError(StatusCode::CONFLICT, "conflict", why),
    }
}

pub async fn ask(research: &Arc<Research>, session: &str, body: &Value) -> Result<Record, HttpError> {
    let b: Body = serde_json::from_value(body.clone()).map_err(|_| bad_request(SHAPE))?;
    let max_cost = b.max_cost.as_deref().map(parse_micro).transpose().map_err(|e| bad_request(format!("maxCost: {e}")))?;
    let ask = Ask { question: b.question, depth: b.depth, sites: b.sites, without: b.without, max_cost };
    let plan = research.plan(session, &ask, None).await.map_err(refused)?;
    research.start(session, plan, By::Owner).await.map_err(refused)
}

/// A job for the list: no findings and no report, only whether there is one.
fn short(r: &Record) -> Value {
    json!({
        "id": r.id, "by": r.by, "question": r.question, "depth": r.depth, "sites": r.sites, "without": r.without, "model": r.model, "reader": r.reader,
        "state": r.state, "step": r.step, "searches": r.searches, "pages": r.pages, "claims": r.claims, "maxPages": r.depth.limits().pages,
        "cost": cost_of(r), "maxCost": r.priced.then(|| format_micro(r.max_cost)), "currency": r.currency,
        "startedAt": r.started_at, "endedAt": r.ended_at, "error": r.error, "hasReport": r.report.is_some(),
    })
}

/// A job with its report, and the report as the file of the button Save.
pub fn whole(r: &Record) -> Value {
    let mut v = short(r);
    v["report"] = json!(r.report);
    v["markdown"] = json!(r.report.as_ref().map(|x| x.markdown()));
    v
}

/// The jobs of a conversation, and what a new one would work with.
pub async fn list(research: &Research, session: &str) -> Result<Value, HttpError> {
    let offer = research.offer(session).await.map_err(refused)?;
    let depths: Vec<Value> = [Depth::Quick, Depth::Normal, Depth::Thorough]
        .into_iter()
        .map(|d| {
            let l = d.limits();
            json!({"depth": d, "pages": l.pages, "searches": l.searches, "minutes": l.time.as_secs() / 60, "maxCost": format_micro(l.cost)})
        })
        .collect();
    let (model, reader, refusal) = match &offer.models {
        Ok((main, reader)) => (Some(main), Some(reader), None),
        Err(e) => (None, None, Some(e.text())),
    };
    let new = json!({"depth": offer.depth, "depths": depths, "model": model, "reader": reader, "refusal": refusal, "priced": offer.priced, "currency": offer.currency});
    Ok(json!({"research": research.list(session).iter().map(short).collect::<Vec<_>>(), "new": new}))
}

async fn known(st: &AppState, session: &str) -> ApiResult<()> {
    st.agent.store().meta(session).await.map(|_| ()).map_err(|_| refused(NoStart::Gone))
}

pub async fn post_research(St(st): St<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let job = ask(&st.research, &id, &body).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id": job.id}))).into_response())
}

pub async fn get_all(St(st): St<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(list(&st.research, &id).await?).into_response())
}

pub async fn get_one(St(st): St<Arc<AppState>>, Path((id, rid)): Path<(String, String)>) -> ApiResult<Response> {
    known(&st, &id).await?;
    let job = st.research.get(&id, &rid).ok_or_else(|| refused(NoStart::Gone))?;
    Ok(Json(whole(&job)).into_response())
}

pub async fn post_stop(St(st): St<Arc<AppState>>, Path((id, rid)): Path<(String, String)>) -> ApiResult<Response> {
    if st.research.stop(&id, &rid) {
        Ok(StatusCode::NO_CONTENT.into_response())
    } else {
        Err(not_found("this research does not run"))
    }
}

pub async fn post_write(St(st): St<Arc<AppState>>, Path((id, rid)): Path<(String, String)>) -> ApiResult<Response> {
    let job = st.research.write(&id, &rid).await.map_err(refused)?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id": job.id}))).into_response())
}
