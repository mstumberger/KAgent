//! What a turn may receive of a project (routes.md section 12.11): the one decision for every door by which content of one project
//! (a memory, a conversation, a skill the agent wrote, a ticket) can reach a turn of another project, or of none. The provider layer
//! checks the turn's project only, so this decision is the guard there, and it fails closed. The daemon installs the gate (its rules
//! and providers) and records each turn's scope; the tools ask `may_receive_in` with the session of their call.

use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// At most this many sessions keep the scope of their last turn (the tools of a turn read it).
const SCOPES: usize = 512;

/// What a turn's text may reach: its project, and the models its requests may go to (the conversation's or the job's model, the chat,
/// fallback and fast models; a route stands for its entries).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnScope {
    pub project: Option<String>,
    pub refs: Vec<String>,
}

/// The daemon's rules as the decision asks them.
pub trait ContentGate: Send + Sync {
    /// Whether content of `project` may go into a turn of `scope`: its rule allows every model of the scope the turn's own rule does
    /// not refuse (no: rules that cannot be read, no model that resolves).
    fn allows(&self, project: &str, scope: &TurnScope) -> bool;
    /// Whether `project` has a rule other than `any` (or the rules cannot be read).
    fn restricts(&self, project: &str) -> bool;
}

tokio::task_local! {
    /// Set around a tool call that has no turn of a provider model behind it: the live voice model and an outside agent (routes.md
    /// 12.11). Such a call is decided without a scope, whatever the session's last turn recorded.
    pub static UNSCOPED: bool;
}

/// Whether the running call is one of those (`UNSCOPED`).
pub fn unscoped() -> bool {
    UNSCOPED.try_with(|u| *u).unwrap_or(false)
}

/// The folders whose rule restricts anything now, or why the rules cannot be read (routes.md section 12.12).
pub type RuledSource = Arc<dyn Fn() -> Result<Vec<String>, String> + Send + Sync>;

/// The project of a session cannot be told: its file or its parent's is missing or unreadable, or no sessions folder is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Untold;

/// The gate and the scope of each session's last turn.
#[derive(Default)]
pub struct ContentRules {
    gate: OnceLock<Arc<dyn ContentGate>>,
    scopes: Mutex<VecDeque<(String, TurnScope)>>,
    /// The ruled folders, for content whose project cannot be told (KAgent's own data, routes.md section 12.12.4).
    ruled: OnceLock<RuledSource>,
    /// The folder of the sessions (`<id>.meta.json`): a change or a file of a session is decided by its project.
    sessions: OnceLock<PathBuf>,
    /// KAgent's `(<config>, <data>)`: what the file tools read there is decided by `doors::data`.
    dirs: OnceLock<(PathBuf, PathBuf)>,
}

impl ContentRules {
    pub fn set_gate(&self, gate: Arc<dyn ContentGate>) {
        let _ = self.gate.set(gate);
    }

    /// The scope of the turn that starts now in `session_id` (its tools read it).
    pub fn set_scope(&self, session_id: &str, scope: TurnScope) {
        if session_id.is_empty() {
            return;
        }
        let mut scopes = self.scopes.lock().unwrap();
        scopes.retain(|(s, _)| s != session_id);
        scopes.push_back((session_id.to_string(), scope));
        while scopes.len() > SCOPES {
            scopes.pop_front();
        }
    }

    /// The scope recorded for the last turn of `session_id`.
    pub fn scope_of(&self, session_id: &str) -> Option<TurnScope> {
        self.scopes.lock().unwrap().iter().find(|(s, _)| s == session_id).map(|(_, scope)| scope.clone())
    }

    /// The scope a tool call of `session_id` is decided with: none for a call of the live voice model or of an outside agent.
    pub fn scope_for_call(&self, session_id: &str) -> Option<TurnScope> {
        if unscoped() {
            return None;
        }
        self.scope_of(session_id)
    }

    /// THE decision (routes.md section 12.11): whether content that carries `project` may be given to a turn of `scope`.
    /// No project, or the turn's own project folder: yes. Else with a scope: the gate (the project's rule allows every model of the
    /// scope); without one (a call outside a turn, the live voice model, an outside agent): only a project with no rule other than
    /// `any`. No gate installed: no.
    pub fn may_receive(&self, scope: Option<&TurnScope>, project: Option<&str>) -> bool {
        let Some(project) = project.map(str::trim).filter(|p| !p.is_empty()) else { return true };
        if scope.and_then(|s| s.project.as_deref()).is_some_and(|own| same_folder(own, project)) {
            return true;
        }
        let Some(gate) = self.gate.get() else { return false };
        match scope {
            Some(scope) => gate.allows(project, scope),
            None => !gate.restricts(project),
        }
    }

    /// `may_receive` for a tool call of `session_id`.
    pub fn may_receive_in(&self, session_id: &str, project: Option<&str>) -> bool {
        self.may_receive(self.scope_for_call(session_id).as_ref(), project)
    }

    pub fn set_ruled(&self, source: RuledSource) {
        let _ = self.ruled.set(source);
    }

    pub fn set_sessions(&self, dir: PathBuf) {
        let _ = self.sessions.set(dir);
    }

    /// KAgent's folders; the sessions are `<data>/sessions`.
    pub fn set_dirs(&self, config: PathBuf, data: PathBuf) {
        self.set_sessions(data.join("sessions"));
        let _ = self.dirs.set((config, data));
    }

    pub fn dirs(&self) -> Option<&(PathBuf, PathBuf)> {
        self.dirs.get()
    }

    /// Content whose project cannot be told (routes.md section 12.12.4): given only when every ruled project's rule would give its
    /// content to `scope`. No rules restrict: yes. The ruled folders unknown or unreadable: no.
    pub fn may_receive_all(&self, scope: Option<&TurnScope>) -> bool {
        let Some(ruled) = self.ruled.get() else { return false };
        match ruled() {
            Ok(folders) => folders.iter().all(|f| self.may_receive(scope, Some(f))),
            Err(_) => false,
        }
    }

    /// Whether any folder has a rule that restricts, or the rules cannot be read (no source installed: none).
    pub fn any_ruled(&self) -> bool {
        self.ruled.get().is_some_and(|ruled| ruled().map(|f| !f.is_empty()).unwrap_or(true))
    }

    /// The project of session `id` (a subagent's: its nearest parent's when it has none of its own); `Err` when it cannot be told.
    pub fn project_of_session(&self, id: &str) -> Result<Option<String>, Untold> {
        let dir = self.sessions.get().ok_or(Untold)?;
        let meta = |id: &str| -> Result<serde_json::Value, Untold> {
            let name: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
            if name.is_empty() {
                return Err(Untold);
            }
            let bytes = std::fs::read(dir.join(format!("{name}.meta.json"))).map_err(|_| Untold)?;
            serde_json::from_slice(&bytes).map_err(|_| Untold)
        };
        // The nearest folder up the parents, at most 8 up; a record on the way that cannot be read cannot tell the project either.
        let mut id = id.to_string();
        for _ in 0..=crate::agent::rule_doors::MAX_PARENTS {
            let m = meta(&id)?;
            if let Some(p) = m.get("project").and_then(serde_json::Value::as_str).filter(|p| !p.trim().is_empty()) {
                return Ok(Some(p.to_string()));
            }
            match m.get("parent").and_then(serde_json::Value::as_str) {
                Some(parent) if parent != id => id = parent.to_string(),
                _ => return Ok(None),
            }
        }
        Err(Untold)
    }

    /// Whether the content of session `source` may go to a tool call of `session_id` (its own session always).
    ///
    /// A session whose project cannot be told is judged as if it were of every ruled project.
    pub fn may_receive_session_in(&self, session_id: &str, source: &str) -> bool {
        if source == session_id {
            return true;
        }
        let scope = self.scope_for_call(session_id);
        match self.project_of_session(source) {
            Ok(project) => self.may_receive(scope.as_ref(), project.as_deref()),
            Err(Untold) => self.may_receive_all(scope.as_ref()),
        }
    }
}

/// `a/./b` and `a/../b` resolved without touching the disk.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// A folder as the project rules key it: links resolved when it exists, else `.` and `..` taken out.
pub fn canonical(folder: &str) -> PathBuf {
    std::fs::canonicalize(folder.trim()).unwrap_or_else(|_| lexical(Path::new(folder.trim())))
}

/// Whether two project folders are the same folder.
fn same_folder(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && canonical(a) == canonical(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gate where `/w/acme` allows only the model `local::m` and `/w/broken` cannot be read.
    struct Gate;
    impl ContentGate for Gate {
        fn allows(&self, project: &str, scope: &TurnScope) -> bool {
            match project {
                "/w/acme" => !scope.refs.is_empty() && scope.refs.iter().all(|r| r == "local::m"),
                "/w/broken" => false,
                _ => true,
            }
        }
        fn restricts(&self, project: &str) -> bool {
            matches!(project, "/w/acme" | "/w/broken")
        }
    }

    fn scope(project: Option<&str>, refs: &[&str]) -> TurnScope {
        TurnScope { project: project.map(String::from), refs: refs.iter().map(|r| r.to_string()).collect() }
    }

    #[test]
    fn the_decision_for_each_kind_of_turn() {
        let rules = ContentRules::default();
        assert!(!rules.may_receive(Some(&scope(None, &["local::m"])), Some("/w/acme")), "no gate installed: fail closed");
        assert!(rules.may_receive(None, None), "content with no project is never restricted");
        rules.set_gate(Arc::new(Gate));
        let remote = scope(None, &["remote::m"]);
        assert!(!rules.may_receive(Some(&remote), Some("/w/acme")));
        assert!(rules.may_receive(Some(&scope(None, &["local::m"])), Some("/w/acme")));
        assert!(rules.may_receive(Some(&scope(Some("/w/acme/./"), &["remote::m"])), Some("/w/acme")), "the turn's own project");
        assert!(rules.may_receive(Some(&scope(Some("/w/acme"), &[])), Some("/w/acme")), "its own project needs no resolvable model");
        assert!(!rules.may_receive(Some(&scope(Some("/w/beta"), &["remote::m"])), Some("/w/acme")));
        assert!(rules.may_receive(Some(&remote), Some("/w/beta")), "a project without a rule");
        assert!(!rules.may_receive(Some(&scope(None, &["local::m"])), Some("/w/broken")), "rules that cannot be read");
        assert!(!rules.may_receive(None, Some("/w/acme")) && rules.may_receive(None, Some("/w/beta")), "no scope: only a restricting project is withheld");
    }

    #[test]
    fn content_whose_project_is_told_by_its_session_or_cannot_be_told() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.meta.json"), r#"{"id":"a","project":"/w/acme"}"#).unwrap();
        std::fs::write(dir.path().join("kid.meta.json"), r#"{"id":"kid","parent":"a"}"#).unwrap();
        std::fs::write(dir.path().join("b.meta.json"), r#"{"id":"b"}"#).unwrap();
        let rules = ContentRules::default();
        rules.set_gate(Arc::new(Gate));
        assert!(rules.project_of_session("a").is_err(), "no sessions folder installed: cannot be told");
        assert!(!rules.may_receive_all(None), "no ruled folders installed: fail closed");
        rules.set_sessions(dir.path().to_path_buf());
        assert_eq!(rules.project_of_session("a"), Ok(Some("/w/acme".into())));
        assert_eq!(rules.project_of_session("kid"), Ok(Some("/w/acme".into())), "a subagent carries its parent's folder");
        assert_eq!(rules.project_of_session("b"), Ok(None));
        assert!(rules.project_of_session("../a").is_ok(), "an id is only its letters, digits and dashes");
        assert!(rules.project_of_session("gone").is_err());
        std::fs::write(dir.path().join("orphan.meta.json"), r#"{"id":"orphan","parent":"gone"}"#).unwrap();
        assert!(rules.project_of_session("orphan").is_err(), "a parent that cannot be read cannot tell either");
        rules.set_ruled(Arc::new(|| Ok(vec!["/w/acme".to_string()])));
        rules.set_scope("c", scope(None, &["remote::m"]));
        assert!(!rules.may_receive_session_in("c", "a") && !rules.may_receive_session_in("c", "kid"));
        assert!(rules.may_receive_session_in("c", "b") && rules.may_receive_session_in("c", "c"));
        assert!(!rules.may_receive_session_in("c", "gone"), "a session that cannot be told: only where every ruled project allows");
        assert!(!rules.may_receive_all(Some(&scope(None, &["remote::m"]))) && rules.may_receive_all(Some(&scope(None, &["local::m"]))));
        let broken = ContentRules::default();
        broken.set_gate(Arc::new(Gate));
        broken.set_ruled(Arc::new(|| Err("the settings file is broken".into())));
        assert!(!broken.may_receive_all(Some(&scope(None, &["local::m"]))), "rules that cannot be read");
        let none = ContentRules::default();
        none.set_gate(Arc::new(Gate));
        none.set_ruled(Arc::new(|| Ok(Vec::new())));
        assert!(none.may_receive_all(None), "no project has a rule: as before");
    }

    #[tokio::test]
    async fn a_call_of_the_live_model_or_an_outside_agent_has_no_scope() {
        let rules = Arc::new(ContentRules::default());
        rules.set_gate(Arc::new(Gate));
        rules.set_scope("s", scope(None, &["local::m"]));
        assert!(rules.may_receive_in("s", Some("/w/acme")), "the pipeline turn's scope allows it");
        let inner = rules.clone();
        let live = UNSCOPED.scope(true, async move { inner.may_receive_in("s", Some("/w/acme")) }).await;
        assert!(!live, "the stale scope of the session is not used for the live model");
        let inner = rules.clone();
        assert!(UNSCOPED.scope(false, async move { inner.may_receive_in("s", Some("/w/acme")) }).await);
        assert!(!rules.may_receive_in("other", Some("/w/acme")), "a session with no recorded scope");
    }
}
