//! The routes of the commands step (import.md section 9, api.md section 14). The owner's token only: an agent token is 403 by the guard
//! of `/api`. Reads files; a skill is written only by a POST, switched off before its file exists.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::server::{bad_request, ApiResult, HttpError};
use crate::skills_import::commands::{self, Command};
use crate::AppState;

use super::sources::Sources;

fn internal(e: impl std::fmt::Display) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

fn view(c: &Command, exists: bool) -> Value {
    let ignored: Vec<Value> = c.ignored.iter().map(|(k, v)| json!({"key": k, "value": v})).collect();
    json!({
        "key": c.key, "name": c.name, "agent": "Claude Code", "where": c.place, "description": c.description, "exists": exists,
        "problems": Vec::<String>::new(), "runs": c.runs, "refs": c.refs, "args": c.args, "ignored": ignored,
    })
}

/// The scan, on a blocking thread, for at most this long.
const SCAN_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

async fn scan_in_time() -> ApiResult<commands::Scan> {
    let home = Sources::home().home;
    let work = tokio::task::spawn_blocking(move || commands::scan(&home));
    match tokio::time::timeout(SCAN_LIMIT, work).await {
        Ok(done) => done.map_err(internal),
        Err(_) => Err(HttpError(StatusCode::GATEWAY_TIMEOUT, "timeout", "reading the commands took too long (a folder that does not answer?): nothing was imported".into())),
    }
}

/// `GET /api/import/commands`: the commands the files hold. Writes nothing.
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let scan = scan_in_time().await?;
    let installed = st.skills.installed();
    let root = st.skills.root(kagent_core::skills::SkillSource::Imported);
    let entries: Vec<Value> = scan.commands.iter().map(|c| view(c, crate::skills_import::is_taken(&c.name, &installed, &root))).collect();
    Ok(Json(json!({"files": scan.files, "commands": entries})).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PostBody {
    pub keys: Vec<String>,
}

/// `POST /api/import/commands`: the chosen commands become skills that are off. The files are read again.
pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b: PostBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{keys: [text]}}: {e}")))?;
    if b.keys.is_empty() {
        return Err(bad_request("keys (the commands to import) must not be empty"));
    }
    // The files are read BEFORE the lock of the imported skills is taken, in a time limit: a folder on a dead mount blocks nothing else.
    let found = scan_in_time().await?;
    let _writers = st.skill_sources.lock().await;
    let mut chosen: Vec<Command> = Vec::new();
    let mut skipped = Vec::new();
    for key in &b.keys {
        match found.commands.iter().find(|c| c.key == *key) {
            Some(c) if !chosen.iter().any(|x| x.key == c.key) => chosen.push(c.clone()),
            Some(_) => {}
            None => skipped.push(json!({"name": key, "reason": "that command is not in the other agent's files any more"})),
        }
    }
    let installed = st.skills.installed();
    let root = st.skills.root(kagent_core::skills::SkillSource::Imported);
    // Off before the first file is written (skills.md section 10).
    let names: Vec<String> = chosen.iter().filter(|c| !crate::skills_import::is_taken(&c.name, &installed, &root)).map(|c| c.name.clone()).collect();
    crate::skills_sources_api::quarantine(&st, &names).await?;
    let (out, written) = commands::import(&chosen, &installed, &root).await;
    let records = commands::records(&chosen, &written);
    if let Err(e) = st.skill_sources.note_import(&records) {
        tracing::warn!("import: where the commands came from is not recorded: {e}");
    }
    st.skills.reload();
    skipped.extend(out.skipped.iter().map(|s| json!({"name": s.name, "reason": s.reason})));
    Ok(Json(json!({"imported": out.imported, "skipped": skipped, "disabled": out.imported})).into_response())
}
