//! A project's rule over recall (memory.md section 12.3): a memory that carries a project with a rule other than `any` goes into a
//! turn only when that rule allows every model the turn may reach. The provider layer checks the turn's project, not the memory's, so
//! this filter is the only guard for recalled text, and it fails closed. What is withheld is counted for the owner's page, never told
//! to the model.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use kagent_providers::ProviderStore;

use super::{recall, today, Memory, MemoryHub};

/// At most this many sessions keep the scope of their last turn (the tools of a turn read it).
const SCOPES: usize = 512;

/// What a turn's text may reach: its project, and the models its requests may go to (the conversation's or the job's model, the chat,
/// fallback and fast models; a route stands for its entries).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecallScope {
    pub project: Option<String>,
    pub refs: Vec<String>,
}

/// The daemon's rules as recall asks them.
pub trait RecallGate: Send + Sync {
    /// Whether a memory of `project` may go into a turn of `scope`.
    fn allows(&self, project: &str, scope: &RecallScope) -> bool;
    /// Whether `project` has a rule other than `any` (or the rules cannot be read).
    fn restricts(&self, project: &str) -> bool;
}

/// The gate over the providers: the rule source the daemon installed, and the one check of `kagent-providers`.
pub struct ProviderGate(pub Arc<ProviderStore>);

impl RecallGate for ProviderGate {
    fn allows(&self, project: &str, scope: &RecallScope) -> bool {
        self.0.content_may_reach(project, scope.project.as_deref(), &scope.refs)
    }

    fn restricts(&self, project: &str) -> bool {
        self.0.restricts(project)
    }
}

/// The recall state of a hub: the gate, the scope of each session's turn, and how often each memory was withheld.
#[derive(Default)]
pub struct RecallRules {
    gate: std::sync::OnceLock<Arc<dyn RecallGate>>,
    scopes: Mutex<VecDeque<(String, RecallScope)>>,
    withheld: Mutex<HashMap<String, u64>>,
}

impl MemoryHub {
    pub fn set_gate(&self, gate: Arc<dyn RecallGate>) {
        let _ = self.recall_rules.gate.set(gate);
    }

    /// The scope of the turn that starts now in `session_id` (its tools read it).
    pub fn set_scope(&self, session_id: &str, scope: RecallScope) {
        if session_id.is_empty() {
            return;
        }
        let mut scopes = self.recall_rules.scopes.lock().unwrap();
        scopes.retain(|(s, _)| s != session_id);
        scopes.push_back((session_id.to_string(), scope));
        while scopes.len() > SCOPES {
            scopes.pop_front();
        }
    }

    pub fn scope_of(&self, session_id: &str) -> Option<RecallScope> {
        self.recall_rules.scopes.lock().unwrap().iter().find(|(s, _)| s == session_id).map(|(_, scope)| scope.clone())
    }

    /// Whether `m` may go into a turn of `scope`. A memory with no project: always. One with a project: only through the gate, and
    /// only with a scope (none: a call outside a turn) - fail closed.
    pub fn recall_allowed(&self, m: &Memory, scope: Option<&RecallScope>) -> bool {
        let Some(project) = m.project.as_deref() else { return true };
        match (self.recall_rules.gate.get(), scope) {
            (Some(gate), Some(scope)) => gate.allows(project, scope),
            _ => false,
        }
    }

    /// Whether `m` is free of a project's rule: no project, or a project without a rule other than `any`. Where no model is checked
    /// (the live voice session), only such memories are used.
    pub fn unruled(&self, m: &Memory) -> bool {
        let Some(project) = m.project.as_deref() else { return true };
        self.recall_rules.gate.get().is_some_and(|gate| !gate.restricts(project))
    }

    /// Count the memories of `held` that the query would have found: withheld from a turn by their project's rule.
    pub(super) fn count_withheld<'a>(&self, held: impl IntoIterator<Item = &'a Memory>, query: &str) {
        let hits = recall::rank(held, query, usize::MAX, today());
        if hits.is_empty() {
            return;
        }
        let mut withheld = self.recall_rules.withheld.lock().unwrap();
        for hit in hits {
            *withheld.entry(hit.memory.name.clone()).or_default() += 1;
        }
    }

    fn count_one(&self, name: &str) {
        *self.recall_rules.withheld.lock().unwrap().entry(name.to_string()).or_default() += 1;
    }

    /// How often `name` was withheld from a turn since the daemon started (memory.md section 12.3).
    pub fn withheld(&self, name: &str) -> u64 {
        self.recall_rules.withheld.lock().unwrap().get(name).copied().unwrap_or(0)
    }

    pub fn withheld_total(&self) -> u64 {
        self.recall_rules.withheld.lock().unwrap().values().sum()
    }

    /// `memory_search` in the turn of `session_id`: the memories its scope allows, by words and by meaning. The ones withheld are
    /// counted, not named.
    pub async fn search_in_turn(&self, session_id: &str, query: &str, limit: usize) -> Vec<Memory> {
        let scope = self.scope_of(session_id);
        let keep = |m: &Memory| self.recall_allowed(m, scope.as_ref());
        let held: Vec<Memory> = self.topics().into_iter().filter(|m| !keep(m)).collect();
        self.count_withheld(&held, query);
        self.search_semantic_for(query, limit, &keep).await
    }

    /// `memory_get` in the turn of `session_id`: a memory its scope does not allow answers as one that does not exist.
    pub fn get_in_turn(&self, session_id: &str, name: &str) -> Option<Memory> {
        let m = self.get(name)?;
        if self.recall_allowed(&m, self.scope_of(session_id).as_ref()) {
            return Some(m);
        }
        self.count_one(name);
        None
    }

    /// The search of the live voice context: only memories free of a project's rule (the live model is not checked by one).
    pub fn search_unruled(&self, query: &str, limit: usize) -> Vec<Memory> {
        let all = self.all();
        let (kept, held): (Vec<&Memory>, Vec<&Memory>) = all.iter().partition(|m| self.unruled(m));
        self.count_withheld(held, query);
        recall::rank(kept, query, limit, today()).into_iter().map(|hit| hit.memory.clone()).collect()
    }
}
