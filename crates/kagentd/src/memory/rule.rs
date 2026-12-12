//! A project's rule over recall (memory.md section 12.3): a memory that carries a project with a rule other than `any` goes into a
//! turn only when that rule allows every model the turn may reach. The provider layer checks the turn's project, not the memory's, so
//! this filter is the only guard for recalled text, and it fails closed. What is withheld is counted for the owner's page, never told
//! to the model.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kagent_core::content_rule::{ContentGate, ContentRules};
use kagent_providers::ProviderStore;

use super::{recall, today, Memory, MemoryHub};

/// What a turn's text may reach (`kagent_core::content_rule::TurnScope`, routes.md section 12.11).
pub type RecallScope = kagent_core::content_rule::TurnScope;

/// The daemon's rules as recall asks them: the gate of the shared decision.
pub use kagent_core::content_rule::ContentGate as RecallGate;

/// The gate over the providers: the rule source the daemon installed, and the one check of `kagent-providers`.
pub struct ProviderGate(pub Arc<ProviderStore>);

impl ContentGate for ProviderGate {
    fn allows(&self, project: &str, scope: &RecallScope) -> bool {
        self.0.content_may_reach(project, scope.project.as_deref(), &scope.refs)
    }

    fn restricts(&self, project: &str) -> bool {
        self.0.restricts(project)
    }
}

/// The recall state of a hub: the shared rules (gate and scopes, one copy for every door) and how often each memory was withheld.
#[derive(Default)]
pub struct RecallRules {
    content: std::sync::OnceLock<Arc<ContentRules>>,
    withheld: Mutex<HashMap<String, u64>>,
    /// The memories recalled for the turn that starts in a session, until the loop takes them for its note (`recalled.rs`).
    pub(super) recalled: Mutex<HashMap<String, Vec<kagent_core::agent::recalled::RecalledMemory>>>,
}

impl RecallRules {
    fn content(&self) -> &Arc<ContentRules> {
        self.content.get_or_init(Default::default)
    }
}

impl MemoryHub {
    /// The shared rules of the daemon (routes.md section 12.11): the sessions, skills and tickets doors use the same copy. Before any
    /// gate or scope is set.
    pub fn with_content_rules(self, rules: Arc<ContentRules>) -> Self {
        let _ = self.recall_rules.content.set(rules);
        self
    }

    /// The shared rules (gate and scopes).
    pub fn content_rules(&self) -> Arc<ContentRules> {
        self.recall_rules.content().clone()
    }

    pub fn set_gate(&self, gate: Arc<dyn RecallGate>) {
        self.recall_rules.content().set_gate(gate);
    }

    /// The scope of the turn that starts now in `session_id` (its tools read it).
    pub fn set_scope(&self, session_id: &str, scope: RecallScope) {
        self.recall_rules.content().set_scope(session_id, scope);
    }

    /// The scope a tool call of `session_id` is decided with (none for the live voice model and an outside agent).
    pub fn scope_of(&self, session_id: &str) -> Option<RecallScope> {
        self.recall_rules.content().scope_for_call(session_id)
    }

    /// Whether `m` may go into a turn of `scope`: the shared decision (routes.md section 12.11).
    pub fn recall_allowed(&self, m: &Memory, scope: Option<&RecallScope>) -> bool {
        self.recall_rules.content().may_receive(scope, m.project.as_deref())
    }

    /// Whether `m` is free of a project's rule: the shared decision without a scope. Where no model is checked (the live voice
    /// session), only such memories are used.
    pub fn unruled(&self, m: &Memory) -> bool {
        self.recall_allowed(m, None)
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
