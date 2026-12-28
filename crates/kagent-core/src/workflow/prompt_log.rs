//! A worker's first model request as it went out (workflows.md section 33.3, security work): kept once per worker session in the run's
//! folder, without the session's note mark (the agent takes it out before this file sees the request), at most 1 MiB a file and 16 MiB a
//! run, redacted and cut by the daemon's filter before it reaches the disk. A profile prompt
//! the run's pins withheld is not stored here either (section 28.1: the run folder has none of it). The export reads these files.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::definition::Role;
use super::engine::Engine;
use super::model::Run;

/// The most a stored request holds.
pub const MAX_BYTES: usize = 1024 * 1024;
/// The most the stored requests of one run hold together.
pub const MAX_RUN_BYTES: u64 = 16 * 1024 * 1024;

/// What the daemon cuts from a request before it is kept; it says what it cut in `left_out`.
pub type PromptFilter = Arc<dyn Fn(&mut SentPrompt) + Send + Sync>;
/// What ends a text that was cut to fit.
pub const CUT_NOTE: &str = "\n[cut: the request was over 1 MiB]";

/// One message of a request: its role and its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentMessage {
    pub role: String,
    pub content: String,
}

/// A request as it went out, without the session's mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentRequest {
    pub model: String,
    pub system: String,
    pub messages: Vec<SentMessage>,
    pub tools: Vec<String>,
}

/// `prompts/<session>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentPrompt {
    pub session: String,
    pub role: String,
    pub task: String,
    pub model: String,
    pub system: String,
    pub messages: Vec<SentMessage>,
    pub tools: Vec<String>,
    /// What was cut before the file was written (33.4).
    #[serde(default)]
    pub left_out: Vec<String>,
    pub cut: bool,
}

/// Where the request of `session` is kept in the run folder `run_dir`; `None` for a session id that is not a plain name.
pub fn path_of(run_dir: &Path, session: &str) -> Option<PathBuf> {
    let plain = !session.is_empty() && session.len() <= 64 && session.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    plain.then(|| run_dir.join("prompts").join(format!("{session}.json")))
}

/// Why the profile prompt of the worker of `role` (of `task`) is withheld by the run's pins, if it is. A worker whose profile cannot be
/// told (the reviewer a team chose) counts as withheld when any profile of the run is.
pub fn withheld(run: &Run, task: &str, role: Role) -> Option<String> {
    let pins = run.pins.as_ref()?;
    let first = || pins.profiles.iter().find_map(|p| p.withheld.clone());
    match profile_of(run, task, role) {
        Some(name) => pins.profiles.iter().filter(|p| p.name == name).find_map(|p| p.withheld.clone()),
        None => first(),
    }
}

/// The profile of the worker of `role` (of `task`, empty for the planner), as the definition names it.
pub fn profile_of(run: &Run, task: &str, role: Role) -> Option<String> {
    if super::team_run::team_role(run, role) {
        return None;
    }
    match role {
        Role::Implementer => run.task(task).and_then(|t| run.definition.worker_for(t)).map(|(w, _)| w.profile.clone()),
        _ => run.definition.step(role).and_then(|s| s.worker.as_ref()).map(|w| w.profile.clone()),
    }
}

/// `text` cut to `limit` bytes, with the note that says so.
fn shorten(text: &mut String, limit: usize) {
    if text.len() > limit {
        *text = crate::util::truncate_str(text, limit).to_string() + CUT_NOTE;
    }
}

/// The file's bytes. Over the cap every text longer than a limit is cut to it, the limit lowered until it fits; when that is not enough
/// (very many messages), the last ones go. A few dozen passes at most, whatever the size: this runs in the agent's loop.
fn fit(p: &mut SentPrompt) -> serde_json::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(p)?;
    if bytes.len() <= MAX_BYTES {
        return Ok(bytes);
    }
    p.cut = true;
    let whole = p.clone();
    let mut limit = MAX_BYTES;
    while bytes.len() > MAX_BYTES && limit > 1024 {
        limit = limit * 3 / 4;
        p.clone_from(&whole);
        shorten(&mut p.system, limit);
        p.messages.iter_mut().for_each(|m| shorten(&mut m.content, limit));
        bytes = serde_json::to_vec_pretty(p)?;
    }
    while bytes.len() > MAX_BYTES && !p.messages.is_empty() {
        let keep = (p.messages.len() as u128 * MAX_BYTES as u128 / bytes.len() as u128) as usize;
        p.messages.truncate(keep.min(p.messages.len() - 1));
        bytes = serde_json::to_vec_pretty(p)?;
    }
    if bytes.len() > MAX_BYTES {
        p.tools.clear();
        bytes = serde_json::to_vec_pretty(p)?;
    }
    Ok(bytes)
}

/// Write it, private and atomically, unless the worker has a file already. Past the run's limit nothing is kept but the marker
/// `<session>.over`.
pub fn write_once(path: &Path, mut prompt: SentPrompt) -> std::io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    let bytes = fit(&mut prompt).map_err(std::io::Error::other)?;
    // One writer at a time, so two workers cannot both take the last room.
    static WRITING: Mutex<()> = Mutex::new(());
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut held = 0;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        for entry in std::fs::read_dir(dir)? {
            held += entry?.metadata()?.len();
        }
    }
    if held + bytes.len() as u64 > MAX_RUN_BYTES {
        return crate::atomic::write_with(&path.with_extension("over"), b"", crate::atomic::Options::PRIVATE_SYNCED);
    }
    crate::atomic::write_with(path, &bytes, crate::atomic::Options::PRIVATE_SYNCED)
}

impl Engine {
    /// The folder of a run (`<data>/runs/<id>`), for who reads its files.
    pub fn run_folder(&self, id: &str) -> PathBuf {
        self.store.run_dir(id)
    }

    /// Connect the request log (called once, with the gate).
    pub(super) fn install_prompt_log(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.agent.set_request_log(Arc::new(move |session, request| {
            if let Some(engine) = weak.upgrade() {
                engine.log_request(session, request);
            }
        }));
    }

    /// What is cut from a worker's first request before it is kept. Without it no request is kept.
    pub fn set_prompt_filter(&self, filter: PromptFilter) {
        *self.prompt_filter.lock().unwrap() = Some(filter);
    }

    /// The first request of a worker goes into its run's folder; a session that is no worker's, or that has its file, costs nothing.
    fn log_request(&self, session: &str, request: &dyn Fn() -> SentRequest) {
        let Some((run_id, task, worker)) = self.owner_of(session) else { return };
        if worker != session {
            return;
        }
        let Some(role) = self.gate.live.lock().unwrap().get(&worker).map(|l| l.role) else { return };
        let Some(path) = path_of(&self.run_folder(&run_id), session) else { return };
        if path.exists() {
            return;
        }
        // Fail closed: what cannot be cut is not kept.
        let Some(filter) = self.prompt_filter.lock().unwrap().clone() else { return };
        let sent = request();
        // A worker that went on in its session (a run from before this record) sends its history: that is not its first request.
        if sent.messages.iter().any(|m| m.role == "assistant") {
            return;
        }
        let Some(run) = self.get(&run_id) else { return };
        let why_withheld = withheld(&run, &task, role);
        // Fail closed: without the daemon's redactor nothing is kept.
        let messages: Option<Vec<SentMessage>> = sent.messages.into_iter().map(|m| self.agent.daemon_redacted(&m.content).map(|content| SentMessage { content, ..m })).collect();
        let (Some(messages), Some(system)) = (messages, self.agent.daemon_redacted(&sent.system)) else { return };
        let mut prompt = SentPrompt { session: session.into(), role: role.word().into(), task, model: sent.model, system, messages, tools: sent.tools, left_out: Vec::new(), cut: false };
        filter(&mut prompt);
        if let Some(why) = why_withheld {
            prompt.system = format!("[not stored: {why}]");
        }
        if let Err(e) = write_once(&path, prompt) {
            tracing::warn!("the first request of the worker {session} is not stored: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(system: String) -> SentPrompt {
        SentPrompt { session: "s-1".into(), role: "planner".into(), task: String::new(), model: "p::m".into(), system, messages: vec![SentMessage { role: "user".into(), content: "do it".into() }], tools: vec!["read_file".into()], left_out: Vec::new(), cut: false }
    }

    #[test]
    fn a_session_id_that_is_a_path_has_no_file_and_a_second_write_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["", "../x", "a/b", "a.json"] {
            assert_eq!(path_of(dir.path(), bad), None, "{bad}");
        }
        let path = path_of(dir.path(), "s-1").unwrap();
        write_once(&path, prompt("first".into())).unwrap();
        write_once(&path, prompt("second".into())).unwrap();
        let kept: SentPrompt = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((kept.system.as_str(), kept.cut), ("first", false));
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
    }

    #[test]
    fn past_the_runs_limit_only_a_marker_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let full = path_of(dir.path(), "s-0").unwrap();
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::File::create(&full).unwrap().set_len(MAX_RUN_BYTES - 10).unwrap();
        let path = path_of(dir.path(), "s-1").unwrap();
        write_once(&path, prompt("s".into())).unwrap();
        assert!(!path.exists() && path.with_extension("over").exists());
    }

    #[test]
    fn many_messages_over_the_cap_still_fit() {
        let mut p = prompt("s".into());
        p.messages = (0..40_000).map(|_| SentMessage { role: "user".into(), content: "x\n\"".into() }).collect();
        let bytes = fit(&mut p).unwrap();
        assert!(bytes.len() <= MAX_BYTES && p.cut);
    }
}
