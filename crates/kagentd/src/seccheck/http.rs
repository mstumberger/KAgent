//! The owner's routes (security-checks.md section 11, api.md section 36), relative to `/api`; `server.rs` puts them behind `guard_api`
//! (an agent token gets 403); a paired phone passes to the plain reads and needs a Step-up for the rest (section 22, `remote/routes.txt`).

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use kagent_core::audit::remote;
use serde_json::{json, Value};

use super::checks::CHECKS;
use super::export::{Download, Of};
use super::settings::{Kind, SeccheckSection, Target};
use super::{internal, phone, revision, targets, Refusal, SecCheck};
use crate::tickets::Tickets;

type Sec = State<Arc<SecCheck>>;
type Answer = Result<Response, Refusal>;

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.status(), Json(json!({"error": {"code": self.code, "message": self.message}}))).into_response()
    }
}

fn ok(v: impl serde::Serialize) -> Answer {
    Ok(Json(v).into_response())
}

/// `ok` for an answer that holds a secret: nobody on the way keeps a copy.
fn unkept(v: impl serde::Serialize) -> Answer {
    kept_by_nobody(StatusCode::OK, v)
}

fn kept_by_nobody(status: StatusCode, v: impl serde::Serialize) -> Answer {
    Ok((status, [(header::CACHE_CONTROL, "no-store")], Json(v)).into_response())
}

fn text<'a>(body: &'a Value, key: &str) -> Option<&'a str> {
    body.get(key).and_then(Value::as_str)
}

impl SecCheck {
    /// A target with its proof, its last run and, with `show`, its secrets (a phone is told what was left out: section 22.2).
    fn view(&self, t: &Target, show: bool) -> Result<Value, Refusal> {
        self.view_in(&self.config(), t, show)
    }

    fn view_in(&self, config: &SeccheckSection, t: &Target, show: bool) -> Result<Value, Refusal> {
        let proof = self.store.proof(t).map_err(internal)?;
        let mut state = json!({"state": proof.state(self.now()).word()});
        for (key, value) in [("at", proof.last_success.map(Value::from)), ("how", proof.how.map(Value::from)), ("problem", proof.problem.map(Value::from))] {
            if let Some(value) = value {
                state[key] = value;
            }
        }
        let mut v = serde_json::to_value(t).map_err(internal)?;
        v["proof"] = state;
        for (key, value) in self.secret_part(t, show)? {
            v[key] = value;
        }
        if let Some(run) = self.store.last_run(&t.id).map_err(internal)? {
            v["lastRun"] = serde_json::to_value(run).map_err(internal)?;
        }
        if t.kind == Kind::Repo {
            v["audit"] = self.deep_view(t)?;
        }
        if t.kind == Kind::Server {
            v["signs"] = self.signs_view(config, &t.id)?;
        }
        Ok(v)
    }
}

impl SecCheck {
    /// The signs on this PC: the owner's switch and list, and the counts of the last look.
    fn this_pc_view(&self, config: &SeccheckSection) -> Value {
        let signs = &config.signs;
        let mut v = json!({"on": signs.this_pc, "trustedPrograms": signs.trusted_programs});
        if let Some(last) = self.host_report().filter(|_| config.enabled && signs.this_pc) {
            v["last"] = json!(last);
        }
        if config.enabled && signs.this_pc && self.host_stuck() {
            v["stuck"] = json!(true);
        }
        v
    }

    /// The attack signs of one server: the owner's switch and box, and what the last pass said (fixed sentences and counts).
    fn signs_view(&self, config: &SeccheckSection, target: &str) -> Result<Value, Refusal> {
        let server = config.signs.server(target);
        let mut v = json!({"on": server.is_some(), "behindProxy": server.is_some_and(|s| s.behind_proxy)});
        if let Some(last) = self.store.signs_record(target).map_err(internal)?.and_then(|r| r.last) {
            v["last"] = serde_json::to_value(last).map_err(internal)?;
        }
        Ok(v)
    }
}

async fn overview(State(s): Sec) -> Answer {
    // The lists and their revision are of one moment (section 4, R1).
    let (stands, revision) = {
        let settings = s.deps.settings.read().unwrap();
        (settings.seccheck_section().ok(), revision::of(&settings))
    };
    let sealed = stands.as_ref().is_some_and(|section| s.matches_seal(section));
    let config = SecCheck::in_force(stands.clone().unwrap_or_default(), sealed);
    let targets: Vec<Value> = config.targets.iter().map(|t| s.view_in(&config, t, phone::at_the_machine())).collect::<Result<_, _>>()?;
    let checks: Vec<Value> = CHECKS.iter().map(|c| json!({"id": c.id, "kinds": c.kinds, "title": c.title, "version": c.version})).collect();
    let mut v = json!({"revision": revision, "enabled": config.enabled, "cloudReports": config.cloud_reports, "changedOutside": !sealed, "targets": targets, "checks": checks, "notChecked": s.not_checked(|_| true)?, "trusted": config.signs.trusted, "thisPc": s.this_pc_view(&config)});
    // What the switches are set to in the file, while they count as off until the owner confirms them.
    if let Some(section) = stands.filter(|_| !sealed) {
        v["pending"] = s.pending(section)?;
    }
    unkept(v)
}

async fn add(State(s): Sec, Json(body): Json<Value>) -> Answer {
    let kind = body.get("kind").cloned().and_then(|k| serde_json::from_value::<Kind>(k).ok()).ok_or_else(|| Refusal::new("bad_target", "kind is repo, site or server"))?;
    let value = text(&body, "value").ok_or_else(|| Refusal::new("bad_target", "value is missing"))?;
    let id = targets::new_id();
    let target = s.recorded(json!({"phase": "target-add", "target": id, "kind": kind}), || s.add_target_as(id.clone(), kind, value, text(&body, "label")))?;
    kept_by_nobody(StatusCode::CREATED, s.view(&target, phone::may_see_secrets())?)
}

async fn remove(State(s): Sec, Path(id): Path<String>) -> Answer {
    s.target(&id)?;
    s.recorded(json!({"phase": "target-remove", "target": id}), || s.remove_target(&id))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn make_decoys(State(s): Sec, Path(id): Path<String>) -> Answer {
    s.target(&id)?;
    let target = s.recorded(json!({"phase": "decoys-make", "target": id}), || s.make_decoys(&id))?;
    unkept(s.view(&target, phone::may_see_secrets())?)
}

async fn remove_decoys(State(s): Sec, Path(id): Path<String>) -> Answer {
    s.target(&id)?;
    s.recorded(json!({"phase": "decoys-remove", "target": id}), || s.remove_decoys(&id))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// The proof token and the decoy paths of a target: the page has them in `overview`, a phone asks here with a Step-up.
async fn secrets(State(s): Sec, Path(id): Path<String>) -> Answer {
    let target = s.target(&id)?;
    s.record_read("secrets", "target", &target.id)?;
    let mut held = s.secret_part(&target, phone::may_see_secrets())?;
    held.insert("id".into(), json!(target.id));
    unkept(held)
}

async fn verify(State(s): Sec, Path(id): Path<String>) -> Answer {
    let target = s.verify(&id, &phone::who()).await?;
    unkept(s.view(&target, phone::at_the_machine())?)
}

async fn run(State(s): Sec, Path(id): Path<String>, Json(body): Json<Value>) -> Answer {
    let started = s.start(&id, text(&body, "check").unwrap_or(""), &phone::who()).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"runId": started.run_id}))).into_response())
}

async fn deep_audit(State(s): Sec, Path(id): Path<String>) -> Answer {
    let started = s.start_deep_audit(&id, &phone::who()).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"runId": started.run_id}))).into_response())
}

async fn cloud_code(State(s): Sec, Path(id): Path<String>, Json(body): Json<Value>) -> Answer {
    let on = body.get("on").and_then(Value::as_bool).ok_or_else(|| Refusal::new("bad_state", "on is true or false"))?;
    let target = s.set_cloud_code(&id, on, &phone::who())?;
    unkept(s.view(&target, phone::at_the_machine())?)
}

async fn stop(State(s): Sec, Path(id): Path<String>) -> Answer {
    ok(json!({"state": s.stop(&id)?}))
}

async fn one_run(State(s): Sec, Path(id): Path<String>) -> Answer {
    ok(s.store.run(&id).map_err(internal)?.ok_or_else(|| Refusal::new("not_found", "no run has this id"))?)
}

async fn findings(State(s): Sec, Query(q): Query<HashMap<String, String>>) -> Answer {
    let (target, state) = (q.get("target").map(String::as_str).filter(|v| !v.is_empty()), q.get("state").map(String::as_str).filter(|v| !v.is_empty()));
    let found: Vec<Value> = s.store.findings(target, state, s.now()).map_err(internal)?.iter().map(phone::finding_view).collect::<Result<_, _>>()?;
    unkept(json!({
        "findings": found,
        "assets": s.store.assets(target).map_err(internal)?,
        "notChecked": s.not_checked(|_| true)?,
    }))
}

async fn set_state(State(s): Sec, Path(id): Path<String>, Json(body): Json<Value>) -> Answer {
    let state = text(&body, "state").unwrap_or("");
    let change = || s.store.set_state(&id, state, text(&body, "reason"), text(&body, "until"), s.now());
    // Only words this route knows and a finding that is there get into the record.
    if !["accepted", "open"].contains(&state) || !s.store.has_finding(&id).map_err(internal)? {
        return unkept(phone::finding_view(&change()?)?);
    }
    unkept(phone::finding_view(&s.recorded(json!({"phase": "finding", "finding": id, "state": state}), change)?)?)
}

/// What a model or the owner wrote about one finding: the page has it in `findings`, a phone asks here with a Step-up.
async fn words(State(s): Sec, Path(id): Path<String>) -> Answer {
    let finding = s.store.finding(&id, s.now())?;
    s.record_read("words", "finding", &finding.id)?;
    unkept(phone::words(&finding))
}

async fn evidence(State(s): Sec, Path((id, sha)): Path<(String, String)>) -> Answer {
    if !s.store.has_finding(&id).map_err(internal)? {
        return Err(Refusal::new("not_found", "no finding has this id"));
    }
    s.record_read("evidence", "finding", &id)?;
    let (row, text) = s.store.evidence(&id, &sha)?;
    unkept(json!({"sha256": row.sha256, "role": row.role, "size": row.size, "text": text}))
}

async fn retest(State(s): Sec, Path(id): Path<String>) -> Answer {
    let started = s.retest(&id, &phone::who()).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({"runId": started.run_id}))).into_response())
}

async fn ticket(State(s): Sec, Extension(tickets): Extension<Arc<Tickets>>, Path(id): Path<String>, Json(body): Json<Value>) -> Answer {
    let (key, created) = s.make_ticket(&tickets, &id, text(&body, "project"), &phone::who()).await?;
    ok(json!({"ticket": key, "created": created}))
}

/// A download (section 20.4, E7): the owner's browser gets the bytes as a file and keeps no copy of the answer.
fn download(d: Download) -> Response {
    let headers = [
        (header::CONTENT_TYPE, d.content_type.to_string()),
        (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{}\"", d.name)),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        (header::CACHE_CONTROL, "no-store".to_string()),
    ];
    (headers, d.bytes).into_response()
}

async fn export(s: Arc<SecCheck>, of: Of, query: HashMap<String, String>) -> Answer {
    let format = query.get("format").cloned().unwrap_or_default();
    // The evidence is read from files.
    let (by, who) = (remote::current(), phone::who());
    let made = tokio::task::spawn_blocking(move || remote::scope_blocking(by, || s.export(&of, &format, &who))).await.map_err(internal)??;
    Ok(download(made))
}

async fn export_finding(State(s): Sec, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> Answer {
    export(s, Of::Finding(id), q).await
}

async fn export_target(State(s): Sec, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> Answer {
    export(s, Of::Target(id), q).await
}

async fn selftest(State(s): Sec, Json(body): Json<Value>) -> Answer {
    ok(json!({"lines": s.selftest(text(&body, "check")).await?}))
}

async fn guide(State(s): Sec) -> Answer {
    ok(s.guide()?)
}

async fn confirm(State(s): Sec, body: Bytes) -> Answer {
    s.confirm_settings(revision::of_confirm(&body)?.as_deref())?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub fn routes<S: Clone + Send + Sync + 'static>(sec: Arc<SecCheck>) -> Router<S> {
    Router::new()
        .route("/seccheck", get(overview))
        .route("/seccheck/settings/confirm", post(confirm))
        .route("/seccheck/selftest", post(selftest))
        .route("/seccheck/targets", post(add))
        .route("/seccheck/targets/{id}", delete(remove))
        .route("/seccheck/targets/{id}/secrets", get(secrets))
        .route("/seccheck/targets/{id}/verify", post(verify))
        .route("/seccheck/targets/{id}/run", post(run))
        .route("/seccheck/targets/{id}/decoys", post(make_decoys).delete(remove_decoys))
        .route("/seccheck/targets/{id}/audit", post(deep_audit))
        .route("/seccheck/targets/{id}/cloud-code", post(cloud_code))
        .route("/seccheck/runs/{id}/stop", post(stop))
        .route("/seccheck/runs/{id}", get(one_run))
        .route("/seccheck/findings", get(findings))
        .route("/seccheck/guide", get(guide))
        .route("/seccheck/findings/{id}/state", post(set_state))
        .route("/seccheck/findings/{id}/words", get(words))
        .route("/seccheck/findings/{id}/evidence/{sha}", get(evidence))
        .route("/seccheck/findings/{id}/retest", post(retest))
        .route("/seccheck/findings/{id}/ticket", post(ticket))
        .route("/seccheck/findings/{id}/export", get(export_finding))
        .route("/seccheck/targets/{id}/export", get(export_target))
        .with_state(sec)
}
