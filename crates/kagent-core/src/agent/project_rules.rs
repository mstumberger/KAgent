//! The provider rule per project as the core sees it (routes.md section 12): the daemon answers from the owner's settings and the
//! providers; the core asks before it starts a subagent, a coder or a workflow worker, and before the agent moves a conversation.
//! The request itself is checked in the provider layer, whatever was asked here.

use std::sync::Arc;

use super::Agent;

/// The daemon's rules.
pub trait ProjectRules: Send + Sync {
    /// Why `model_ref` (a model or a route; empty: the chat model) must not receive the content of `project`: the sentence a start
    /// is refused with. `None`: it may.
    fn model(&self, project: &str, model_ref: &str) -> Option<String>;
    /// Why coder profile `profile` must not be started in `project` (a coding agent talks to its own provider: only an explicit allow).
    fn coder(&self, project: &str, profile: &str) -> Option<String>;
    /// The rule of `project` in words ("project acme allows only local providers") when it restricts anything; `None` without one.
    fn restricts(&self, project: &str) -> Option<String>;
}

impl Agent {
    /// The daemon's rules, from now on.
    pub fn set_project_rules(&self, rules: Arc<dyn ProjectRules>) {
        *self.project_rules.lock().unwrap() = Some(rules);
    }

    pub fn project_rules(&self) -> Option<Arc<dyn ProjectRules>> {
        self.project_rules.lock().unwrap().clone()
    }

    /// Why `model_ref` may not work in `project` (no project, or no rules: never).
    pub fn rule_refuses_model(&self, project: Option<&str>, model_ref: &str) -> Option<String> {
        self.project_rules()?.model(project.filter(|p| !p.trim().is_empty())?, model_ref)
    }

    /// Why coder profile `profile` may not start in `project`.
    pub fn rule_refuses_coder(&self, project: &str, profile: &str) -> Option<String> {
        self.project_rules()?.coder(project, profile)
    }

    /// The rule of `project` in words, when it restricts anything.
    pub fn rule_of(&self, project: &str) -> Option<String> {
        self.project_rules()?.restricts(project)
    }
}
