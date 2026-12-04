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

/// The gate and the scope of each session's last turn.
#[derive(Default)]
pub struct ContentRules {
    gate: OnceLock<Arc<dyn ContentGate>>,
    scopes: Mutex<VecDeque<(String, TurnScope)>>,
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
