//! The history of coding agents on the daemon's side (coders.md sections 7.1, 7.2 and 7.5): the index made into records with the
//! known projects, the runs of KAgent and what other programs hold; every title and text through the redactors; the list of the
//! conversations runs of KAgent made (`<data>/coders/made.jsonl`, KAgent's own file); and `GET /api/coders/sessions`.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::agent::children::history::{CoderHistory, CoderSession};
use kagent_core::agent::children::CoderTool;
use kagent_core::safety::shown;
use serde::Deserialize;
use serde_json::{json, Value};

use super::index::{record, Known};
use super::transcript::{each_line, last_messages};
use super::Coders;
use crate::server::{bad_request, ApiResult};
use crate::AppState;

/// The list of the conversations runs of KAgent made is compacted past this size.
const MADE_MAX: u64 = 1 << 20;

pub fn made_path(data: &Path) -> PathBuf {
    data.join("coders").join("made.jsonl")
}

/// The conversations runs of KAgent made: the tool's id -> (the run's child session, its title). The last line of an id wins.
pub fn read_made(data: &Path) -> HashMap<String, (String, String)> {
    let path = made_path(data);
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let mut made = HashMap::new();
    let _ = each_line(&path, size.saturating_sub(2 * MADE_MAX), 2 * MADE_MAX, |v: Value| {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        if let (Some(id), Some(run)) = (s("id"), s("run")) {
            made.insert(id.to_ascii_lowercase(), (run, s("title").unwrap_or_default()));
        }
    });
    made
}

/// Note that run `run` (titled `title`) uses the tool's conversation `id`.
pub fn note_made(data: &Path, id: &str, run: &str, title: &str) {
    let path = made_path(data);
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(data));
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MADE_MAX) {
        let all = read_made(data);
        let text: String = all.iter().map(|(id, (run, title))| format!("{}\n", json!({"id": id, "run": run, "title": title}))).collect();
        let _ = kagent_core::atomic::write(&path, text.as_bytes());
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{}", json!({"id": id.to_ascii_lowercase(), "run": run, "title": title}));
    }
}

impl Coders {
    /// A text of another tool's conversation as it may be shown: the secrets of `import::redact` and the daemon's redactor.
    pub(crate) fn clean(&self, text: &str) -> String {
        (self.redact)(&crate::import::redact::secrets(text))
    }

    fn canonical_projects(&self) -> Vec<PathBuf> {
        self.projects().iter().map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())).collect()
    }

    /// The index now (blocking, bounded): `busy` holds the ids runs of KAgent use.
    pub(crate) fn history(&self, tool: Option<CoderTool>, busy: &[String]) -> CoderHistory {
        let walk = self.index.walk(tool);
        let projects = self.canonical_projects();
        let made = read_made(&self.data);
        let held = self.index.held();
        let names = if tool == Some(CoderTool::Claude) { HashMap::new() } else { self.index.codex_names() };
        let known = Known { projects: &projects, made: &made, busy, held: &held, names: &names };
        let sessions = walk
            .found
            .iter()
            .map(|f| {
                let mut r = record(f, &known);
                // The title is only ever shown: its hidden characters become visible. The folder stays the real path (the run, the checks and
                // the terminal use it); every place that shows it escapes it.
                r.title = shown(&self.clean(&r.title), false);
                r
            })
            .collect();
        CoderHistory { sessions, cut: walk.cut, skipped: walk.skipped }
    }

    /// The last messages of one conversation, redacted.
    pub(crate) fn session_text(&self, session: &CoderSession, max_chars: usize) -> Result<String, String> {
        let walk = self.index.walk(Some(session.tool));
        let found = walk.found.iter().find(|f| f.id == session.id).ok_or_else(|| format!("no conversation '{}' of a coding agent on this machine", session.id))?;
        let text = last_messages(found.tool, &found.path, found.len, max_chars).map_err(|e| format!("the conversation could not be read: {e}"))?;
        Ok(kagent_core::agent::children::cut(&shown(&self.clean(&text), true), max_chars).to_string())
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionsQuery {
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// GET `/api/coders/sessions`: the owner's page. No project rule filters it: the owner reads his own machine.
pub async fn sessions(State(st): State<Arc<AppState>>, Query(q): Query<SessionsQuery>) -> ApiResult<Response> {
    let tool = match q.tool.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        None => None,
        Some(word) => Some(CoderTool::parse(word).filter(|t| matches!(t, CoderTool::Claude | CoderTool::Codex)).ok_or_else(|| bad_request(format!("unknown tool '{word}': claude or codex")))?),
    };
    Ok(Json(sessions_view(&st.coders, tool, q.project.as_deref(), q.limit.unwrap_or(200).clamp(1, 200)).await).into_response())
}

pub async fn sessions_view(coders: &Arc<Coders>, tool: Option<CoderTool>, project: Option<&str>, limit: usize) -> Value {
    let busy = match coders.agent() {
        Some(agent) => agent.coder_sessions_in_use().await,
        None => Vec::new(),
    };
    let me = coders.clone();
    let mut history = tokio::task::spawn_blocking(move || me.history(tool, &busy)).await.unwrap_or_default();
    if let Some(wanted) = project.map(str::trim).filter(|p| !p.is_empty()) {
        let folder = if wanted.starts_with('/') { Some(PathBuf::from(wanted)) } else { kagent_core::tools::xdg::find_project(&coders.projects(), wanted) };
        let folder = folder.map(|f| std::fs::canonicalize(&f).unwrap_or(f));
        history.sessions.retain(|s| folder.as_ref().is_some_and(|f| s.project.as_deref().is_some_and(|p| Path::new(p) == f) || s.folder.as_deref().is_some_and(|d| Path::new(d).starts_with(f))));
    }
    history.sessions.truncate(limit);
    // The page shows the folders: escaped here, never in the records.
    for s in &mut history.sessions {
        s.folder = s.folder.as_deref().map(|d| shown(d, false));
        s.project = s.project.as_deref().map(|d| shown(d, false));
    }
    json!(history)
}
