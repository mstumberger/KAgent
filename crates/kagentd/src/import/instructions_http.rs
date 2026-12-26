//! The routes of the instruction files step (import.md section 10, api.md section 14). The owner's token only: an agent token is 403 by
//! the guard of `/api` (the walk of `agent_api/tests_walk.rs` reads the table). `GET` reads files and writes nothing; `POST` reads the
//! files AGAIN and saves one HELD memory per chosen file (`memory.md` section 11.1). An instruction file is untrusted text: it is shown
//! as text, stored as text and sent to no model before the owner accepts it. The logic is in plain functions over the memory hub, so a
//! test needs no `AppState`; the two handlers only gather the inputs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};

use super::instructions::{scan, shown_path, Found, Scan, Scope};
use super::instructions_prep::cut;
use super::sources::Sources;
use crate::memory::{Memory, MemoryHub, MemorySource, MemoryType, NewMemory, Origin, SaveMode};
use crate::server::{bad_request, ApiResult, HttpError};
use crate::AppState;

/// The scan, on a blocking thread, for at most this long.
const SCAN_LIMIT: Duration = Duration::from_secs(10);
/// At most this many files in one POST.
pub const MAX_CHOSEN: usize = 20;
/// At most this many imported memories wait for the owner's review.
pub const MAX_WAITING: usize = 50;

fn internal(e: impl std::fmt::Display) -> HttpError {
    HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string())
}

/// Every memory, the held ones included: the states of a file and the count of the waiting. The only reader of the raw list in this file.
fn known(hub: &MemoryHub) -> Vec<Memory> {
    hub.owner_all()
}

/// How a file stands among the memories (import.md section 10.3).
enum Stand {
    New,
    /// A memory with this path and this hash exists (accepted, waiting or forgotten).
    Same { name: String, on: String },
    /// A memory with this path and another hash exists: the tick adds a NEW memory, the old one is not touched.
    Changed,
}

fn state_of(f: &Found, memories: &[Memory]) -> Stand {
    let path = f.path.to_string_lossy();
    let mut seen = false;
    for m in memories {
        if let Some(o) = &m.origin {
            if o.path == path {
                if o.hash == f.hash {
                    return Stand::Same { name: m.name.clone(), on: m.created.to_string() };
                }
                seen = true;
            }
        }
    }
    if seen { Stand::Changed } else { Stand::New }
}

fn waiting(memories: &[Memory]) -> usize {
    // Held imports only: a waiting browser capture has its own cap (memory.md section 11).
    memories.iter().filter(|m| m.held() && m.source == crate::memory::MemorySource::Import).count()
}

/// What the card shows of one file. The text is the text AS IT WILL BE STORED (masked, hidden characters visible), never markup.
fn view(f: &Found, memories: &[Memory], home: &Path) -> Value {
    let state = state_of(f, memories);
    let (word, imported) = match &state {
        Stand::New => ("new", None),
        Stand::Same { name, on } => ("same", Some(json!({"name": name, "on": on}))),
        Stand::Changed => ("changed", None),
    };
    let scope = match &f.scope {
        Scope::User => Value::Null,
        Scope::Project(p) => json!(shown_path(p, home)),
    };
    let mut v = json!({
        "key": f.key, "agent": f.agent.label(), "agentId": f.agent.id(), "kind": f.kind, "path": f.shown, "project": scope,
        "size": f.size, "hash": f.hash, "state": word, "importedAs": imported, "refusal": f.refusal,
        "importable": f.refusal.is_none() && !matches!(state, Stand::Same { .. }),
    });
    if let Some(p) = &f.prepared {
        let ignored: Vec<Value> = p.frontmatter.iter().map(|(k, val)| json!({"key": k, "value": val})).collect();
        v["lines"] = json!(p.lines);
        v["preview"] = json!(p.preview);
        v["refs"] = json!(p.refs);
        v["ignored"] = json!(ignored);
        v["appliesTo"] = json!(p.applies_to);
        v["cut"] = json!(p.cut);
        v["secrets"] = json!(p.secrets);
        v["hidden"] = json!(p.hidden);
    }
    v
}

/// The answer of the look: the files, what was not offered and why, how many imported files wait.
pub fn look_view(hub: &MemoryHub, found: &Scan, home: &Path) -> Value {
    let memories = known(hub);
    let files: Vec<Value> = found.found.iter().map(|f| view(f, &memories, home)).collect();
    let notes: Vec<Value> = found.notes.iter().map(|n| json!({"path": n.path, "reason": n.reason})).collect();
    json!({"files": files, "notes": notes, "waiting": waiting(&memories), "maxWaiting": MAX_WAITING})
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PostBody {
    pub files: Vec<Choice>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Choice {
    pub key: String,
    pub hash: String,
}

/// The body of the POST, or why it is refused (400).
pub fn parse_post(body: Value) -> ApiResult<Vec<Choice>> {
    let b: PostBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{files: [{{key, hash}}]}}: {e}")))?;
    if b.files.is_empty() || b.files.len() > MAX_CHOSEN {
        return Err(bad_request(format!("files holds {} entries; choose 1 to {MAX_CHOSEN}", b.files.len())));
    }
    Ok(b.files)
}

/// Save the chosen files as held memories. `found` is a scan made just now: a file that is gone or has another hash than the card's
/// is skipped with its reason, and so is one that is imported already or that cannot be.
pub fn store(hub: &MemoryHub, found: &Scan, chosen: &[Choice]) -> Value {
    let (mut imported, mut skipped) = (Vec::new(), Vec::new());
    let mut done: Vec<&str> = Vec::new();
    for c in chosen {
        if done.contains(&c.key.as_str()) {
            continue;
        }
        done.push(&c.key);
        let Some(f) = found.found.iter().find(|f| f.key == c.key) else {
            skipped.push(json!({"path": cut(&c.key, 40), "reason": "that file is not there any more"}));
            continue;
        };
        let skip = |reason: &str| json!({"path": f.shown, "reason": reason});
        let memories = known(hub);
        if f.hash != c.hash {
            skipped.push(skip("the file changed since you looked: press Look again"));
        } else if let Some(why) = &f.refusal {
            skipped.push(skip(why));
        } else if matches!(state_of(f, &memories), Stand::Same { .. }) {
            skipped.push(skip("imported already"));
        } else if waiting(&memories) >= MAX_WAITING {
            skipped.push(skip(&format!("{MAX_WAITING} imported files wait for your review: accept or delete some first")));
        } else {
            match save(hub, f) {
                Ok(name) => imported.push(json!({"name": name, "path": f.shown})),
                Err(why) => skipped.push(skip(&why)),
            }
        }
    }
    json!({"imported": imported, "skipped": skipped})
}

/// The hold is the save: source `import` is never reviewed (`memory/store.rs`), so no model path sees the memory until the owner accepts.
fn save(hub: &MemoryHub, f: &Found) -> Result<String, String> {
    let p = f.prepared.as_ref().ok_or("nothing to store")?;
    let project = match &f.scope {
        Scope::User => None,
        Scope::Project(path) => Some(path.to_string_lossy().to_string()),
    };
    let origin = Origin { from: f.agent.id().to_string(), path: f.path.to_string_lossy().to_string(), hash: f.hash.clone(), at: Utc::now() };
    let new = NewMemory { name: f.name.clone(), description: f.description.clone(), r#type: MemoryType::Reference, body: p.body.clone(), source: MemorySource::Import, project, origin: Some(origin) };
    hub.save(&new, None, SaveMode::Create).map(|(m, _)| m.name).map_err(|e| e.to_string())
}

async fn scan_in_time(st: &AppState) -> ApiResult<(Scan, PathBuf)> {
    let home = Sources::home().home;
    let roots = st.settings.read().unwrap().desktop_prefs().project_roots;
    let projects: Vec<PathBuf> = kagent_core::tools::xdg::projects(&roots).into_iter().filter_map(|p| std::fs::canonicalize(p).ok()).collect();
    let paths = crate::paths::Paths::resolve();
    let own = vec![paths.config, paths.data];
    let token = st.services.redact.read().ok().and_then(|r| r.clone());
    let at = home.clone();
    let work = tokio::task::spawn_blocking(move || scan(&at, &projects, &own, token.as_ref(), Instant::now() + SCAN_LIMIT));
    match tokio::time::timeout(SCAN_LIMIT, work).await {
        Ok(done) => done.map(|s| (s, home)).map_err(internal),
        Err(_) => Err(HttpError(StatusCode::GATEWAY_TIMEOUT, "timeout", "reading the files took too long (a folder that does not answer?): nothing was imported".into())),
    }
}

/// `GET /api/import/instructions`: the instruction files found. Writes nothing.
pub async fn get(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    let (found, home) = scan_in_time(&st).await?;
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    Ok(Json(look_view(&st.memory, &found, &home)).into_response())
}

/// `POST /api/import/instructions`: the chosen files become memories that wait for the owner's review. The files are read again.
pub async fn post(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let chosen = parse_post(body)?;
    let (found, _) = scan_in_time(&st).await?;
    Ok(Json(store(&st.memory, &found, &chosen)).into_response())
}
