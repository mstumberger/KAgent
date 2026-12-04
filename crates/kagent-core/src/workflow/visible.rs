//! Whose runs a conversation may hear of (routes.md section 12.11): a run belongs to its project folder, and what it holds (its
//! title, its tasks' titles, its workers' questions, its report) is content of that project. The decision is the one every other door
//! asks, `ContentRules::may_receive`; this file only asks it for the engine's doors: what the Brain's tools show of a run, and what
//! the engine sends to the conversation that started it. No rules installed (a rig without a daemon): nothing is restricted.

use std::sync::Arc;

use super::model::Run;
use super::Engine;
use crate::content_rule::{ContentRules, TurnScope};

impl Engine {
    /// The daemon's shared decision (set once at start).
    pub fn set_content_rules(&self, rules: Arc<ContentRules>) {
        *self.content.lock().unwrap() = Some(rules);
    }

    /// Whether the turn of `session` may receive content of a run of `project` (a tool call: the scope of its turn).
    pub fn may_receive_run(&self, session: &str, project: &str) -> bool {
        match self.content.lock().unwrap().clone() {
            Some(rules) => rules.may_receive_in(session, Some(project)),
            None => true,
        }
    }

    /// The run `id`, only when the turn of `session` may receive it: a run that is withheld is as good as one that does not exist.
    pub fn run_for(&self, session: &str, id: &str) -> Option<Run> {
        self.get(id).filter(|r| self.may_receive_run(session, &r.project))
    }

    /// `list`, without the runs the turn of `session` may not receive.
    pub fn list_for(&self, session: &str, project: Option<&str>) -> Vec<Run> {
        self.list(project).into_iter().filter(|r| self.may_receive_run(session, &r.project)).collect()
    }

    /// Whether the conversation `origin` that started a run of `project` may be sent that run's questions, report and notices:
    /// the same decision, with the scope of its last turn and its own project folder (it started the run, but it may not be in the
    /// project the run belongs to). Fails closed: no recorded turn means no model that resolves.
    pub(super) async fn origin_hears(&self, origin: &str, project: &str) -> bool {
        let Some(rules) = self.content.lock().unwrap().clone() else { return true };
        let own = self.agent.project(origin).await.ok().flatten();
        let mut scope = rules.scope_of(origin).unwrap_or_default();
        if own.is_some() {
            scope.project = own;
        }
        rules.may_receive(Some(&TurnScope { project: scope.project, refs: scope.refs }), Some(project))
    }
}
