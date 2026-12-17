//! `POST /api/coders/terminal` (coders.md section 7.4): the owner's click opens his terminal in a conversation's folder with the
//! interactive line of its tool (`claude --resume <id>`, `codex resume <id>`). It is an owner route (`guard_api`): no model, agent
//! token, voice, Telegram or research run reaches it, and no tool posts to it. The command is an argument list, never a shell string;
//! the id is a canonical UUID the index has.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::agent::children::history::{is_session_id, SessionState, ALREADY_RUNNING, IN_USE};
use kagent_core::agent::children::CoderTool;
use kagent_core::platform::Desktop;
use serde::Deserialize;
use serde_json::{json, Value};

use super::Coders;
use crate::server::{bad_request, error_body, ApiResult};
use crate::AppState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalBody {
    pub tool: String,
    pub session_id: String,
    #[serde(default)]
    pub project: Option<String>,
}

/// Why a terminal was not opened: the status and the sentence.
pub type Refusal = (StatusCode, String);

fn refuse(status: StatusCode, why: impl Into<String>) -> Refusal {
    (status, why.into())
}

/// The interactive line of a tool for a conversation.
pub fn command(tool: CoderTool, binary: &Path, id: &str) -> Vec<String> {
    let resume: &[&str] = if tool == CoderTool::Codex { &["resume"] } else { &["--resume"] };
    std::iter::once(binary.display().to_string()).chain(resume.iter().map(|s| s.to_string())).chain([id.to_string()]).collect()
}

impl Coders {
    /// Where the terminals are looked for: `PATH`, or a test's own folder.
    fn which_terminal(&self, name: &str) -> Option<PathBuf> {
        match self.terminal_dir.read().unwrap().as_ref() {
            Some(dir) => Some(dir.join(name)).filter(|p| p.is_file()),
            None => kagent_core::tools::xdg::which(name),
        }
    }

    /// Open the owner's terminal with conversation `id` of `tool`: the name of the terminal, or the refusal.
    pub async fn open_terminal(self: &Arc<Self>, body: &TerminalBody, desktop: Desktop) -> Result<&'static str, Refusal> {
        let tool = CoderTool::parse(&body.tool).filter(|t| matches!(t, CoderTool::Claude | CoderTool::Codex)).ok_or_else(|| refuse(StatusCode::BAD_REQUEST, format!("unknown tool '{}': claude or codex", body.tool)))?;
        let id = body.session_id.trim().to_ascii_lowercase();
        if !is_session_id(&id) {
            return Err(refuse(StatusCode::BAD_REQUEST, "sessionId is the whole id of a conversation (a UUID)"));
        }
        let busy = match self.agent() {
            Some(agent) => agent.coder_sessions_in_use().await,
            None => Vec::new(),
        };
        let me = self.clone();
        let history = tokio::task::spawn_blocking(move || me.history(Some(tool), &busy)).await.map_err(|e| refuse(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let session = history.sessions.into_iter().find(|s| s.id == id).ok_or_else(|| refuse(StatusCode::NOT_FOUND, format!("no conversation '{id}' of {} on this machine", tool.label())))?;
        match session.state {
            SessionState::Running => return Err(refuse(StatusCode::CONFLICT, ALREADY_RUNNING)),
            SessionState::InUse => return Err(refuse(StatusCode::CONFLICT, IN_USE)),
            SessionState::FolderGone => return Err(refuse(StatusCode::CONFLICT, format!("its folder is gone: {}", kagent_core::safety::shown(session.folder.as_deref().unwrap_or("?"), false)))),
            SessionState::Idle => {}
        }
        let folder = session.folder.as_deref().map(PathBuf::from).filter(|f| f.is_absolute() && f.is_dir()).ok_or_else(|| refuse(StatusCode::CONFLICT, "the folder of this conversation is not known"))?;
        if let Some(named) = body.project.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            if canon(Path::new(named)) != canon(&folder) {
                return Err(refuse(StatusCode::BAD_REQUEST, format!("project is not the folder of this conversation: {}", kagent_core::safety::shown(&folder.to_string_lossy(), false))));
            }
        }
        let adapter = self.adapter(tool).ok_or_else(|| refuse(StatusCode::BAD_REQUEST, format!("{} has no adapter in this build", tool.label())))?;
        let binary = super::probe::find(self.settings().binary(tool), adapter.command()).ok_or_else(|| refuse(StatusCode::BAD_REQUEST, format!("{} is not installed", tool.label())))?;
        let line = command(tool, &binary, &id);
        let (name, argv) = kagent_core::platform::terminal::argv(desktop, |n| self.which_terminal(n), &folder, &line).ok_or_else(|| refuse(StatusCode::BAD_REQUEST, "no terminal found (konsole, gnome-terminal, xterm)"))?;
        kagent_core::footprint::note_spawn(&argv[0]);
        let mut cmd = tokio::process::Command::new(&argv[0]);
        cmd.args(&argv[1..]).current_dir(&folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
        // The daemon's own variables (its token among them) and those that tell Claude Code it runs inside another stay here.
        for (key, _) in std::env::vars() {
            if key.starts_with("KAGENT") || key == "CLAUDECODE" || key == "CLAUDE_CODE_ENTRYPOINT" {
                cmd.env_remove(key);
            }
        }
        let mut child = cmd.spawn().map_err(|e| refuse(StatusCode::BAD_REQUEST, format!("{name} could not be started: {e}")))?;
        // The terminal lives on its own; its end is collected so it leaves no zombie.
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
        tracing::info!("the owner opened {} conversation {id} in {name}", tool.label());
        Ok(name)
    }
}

/// POST `/api/coders/terminal`.
pub async fn open(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let body: TerminalBody = serde_json::from_value(body).map_err(|e| bad_request(format!("expected {{tool, sessionId, project?}}: {e}")))?;
    Ok(match st.coders.open_terminal(&body, kagent_core::platform::desktop()).await {
        Ok(terminal) => Json(json!({"ok": true, "terminal": terminal})).into_response(),
        Err((status, why)) => {
            let code = match status {
                StatusCode::NOT_FOUND => "not_found",
                StatusCode::CONFLICT => "conflict",
                StatusCode::BAD_REQUEST => "bad_request",
                _ => "internal",
            };
            (status, [(axum::http::header::CONTENT_TYPE, "application/json")], error_body(code, &why)).into_response()
        }
    })
}
