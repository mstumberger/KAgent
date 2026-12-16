//! The routes of Settings -> Import (import.md section 6, api.md section 14): what is on the machine, and a job that imports (or only
//! previews) the chosen sessions, polled while it runs. One job at a time; nothing is read before `POST /api/import/jobs`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Duration, Utc};
use kagent_core::protocol::AgentEvent;
use serde::Deserialize;
use serde_json::{json, Value};

use super::cli::{env_for, parse_since};
use super::core::{self, Request, SessionResult, Status, FILTERED};
use super::model::Source;
use super::scan;
use super::sources::Sources;
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

#[derive(Default)]
struct JobState {
    state: &'static str,
    done: usize,
    total: usize,
    filtered: usize,
    results: Vec<SessionResult>,
    error: Option<String>,
}

struct Job {
    id: String,
    dry_run: bool,
    source: &'static str,
    state: Mutex<JobState>,
}

/// The jobs of this run of the daemon (the last few).
#[derive(Default)]
pub struct Jobs {
    list: Mutex<VecDeque<Arc<Job>>>,
    seq: AtomicU32,
}

const KEPT: usize = 6;

impl Job {
    fn view(&self) -> Value {
        let s = self.state.lock().unwrap();
        json!({"id": self.id, "dryRun": self.dry_run, "source": self.source, "state": s.state, "done": s.done, "total": s.total, "filtered": s.filtered, "results": s.results, "error": s.error})
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartBody {
    pub source: String,
    /// `7d`, `30d`, `8w` or `all`.
    #[serde(default)]
    pub since: Option<String>,
    #[serde(default)]
    pub projects: Vec<String>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub create_projects: bool,
}

fn env_of(st: &AppState) -> core::Env {
    let mut env = env_for(&crate::paths::Paths::resolve(), Sources::home());
    let roots = st.settings.read().unwrap().desktop_prefs().project_roots;
    env.projects = kagent_core::tools::xdg::projects(&roots).into_iter().filter_map(|p| std::fs::canonicalize(p).ok()).collect();
    env.token = st.services.redact.read().ok().and_then(|r| r.clone());
    env
}

/// `GET /api/import/scan`: per source what is there, by counting.
pub async fn get_scan(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let env = env_of(&st);
    let sources = tokio::task::spawn_blocking(move || scan::scan(&env)).await.map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
    Ok(Json(json!({"sources": sources})).into_response())
}

/// `POST /api/import/jobs`.
pub async fn start(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: StartBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{source, since?, projects?, dryRun?, createProjects?}}: {e}")))?;
    let source = Source::parse(&b.source).ok_or_else(|| bad_request("source is claude, zcode or copilot"))?;
    let days = match b.since.as_deref() {
        Some(s) => parse_since(s).map_err(bad_request)?,
        None => None,
    };
    let job = {
        let jobs = &st.import_jobs;
        let mut list = jobs.list.lock().unwrap();
        if list.iter().any(|j| j.state.lock().unwrap().state == "running") {
            return Err(HttpError(StatusCode::CONFLICT, "conflict", "an import is running: wait for it".into()));
        }
        let job = Arc::new(Job { id: format!("imp{}", jobs.seq.fetch_add(1, Ordering::Relaxed) + 1), dry_run: b.dry_run, source: source.id(), state: Mutex::new(JobState { state: "running", ..Default::default() }) });
        list.push_back(job.clone());
        while list.len() > KEPT {
            list.pop_front();
        }
        job
    };
    let req = Request { source, since: days.map(|d| Utc::now() - Duration::days(d)), projects: b.projects, dry_run: b.dry_run, create_projects: b.create_projects };
    let env = env_of(&st);
    let (id, running) = (job.id.clone(), job.clone());
    let events = st.events.clone();
    let store = st.agent.store().clone();
    tokio::spawn(async move {
        let for_job = running.clone();
        let done = tokio::task::spawn_blocking(move || {
            core::run(&env, &req, &mut |done, total, r| {
                let mut s = for_job.state.lock().unwrap();
                (s.done, s.total) = (done, total);
                if r.status == Status::Skipped && FILTERED.contains(&r.reason.as_str()) {
                    s.filtered += 1;
                } else {
                    s.results.push(r.clone());
                }
            })
        })
        .await;
        let ended = {
            let mut s = running.state.lock().unwrap();
            match done {
                Ok(Ok(_)) => s.state = "done",
                Ok(Err(e)) => (s.state, s.error) = ("failed", Some(e)),
                Err(e) => (s.state, s.error) = ("failed", Some(format!("the import stopped: {e}"))),
            }
            s.results.iter().filter(|r| matches!(r.status, Status::Imported | Status::Updated)).map(|r| r.session_id.clone()).collect::<Vec<_>>()
        };
        // The sidebar learns of what was made.
        if !running.dry_run {
            for sid in ended {
                if let Ok(meta) = store.meta(&sid).await {
                    let _ = events.send(AgentEvent::SessionMetaChanged { session_id: sid, meta: Box::new(meta) });
                }
            }
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({"id": id}))).into_response())
}

/// `GET /api/import/jobs/:id`.
pub async fn get_job(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Response> {
    let job = st.import_jobs.list.lock().unwrap().iter().find(|j| j.id == id).cloned();
    Ok(Json(job.ok_or_else(|| not_found(format!("no import job {id}")))?.view()).into_response())
}
