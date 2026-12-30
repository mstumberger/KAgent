//! Routes in the loop (routes.md section 3): the turn's walk over an ordered list of models. The daemon's route book answers which
//! models a turn may use now, in order (`Routes::walk`) and is told how each request went (`failed`, `answered`); this file is the
//! loop's side: it applies the first step, keeps the queue of the others and moves to the next step when a request fails.

use std::collections::VecDeque;
use std::sync::Arc;

use super::{Agent, AgentConfig};
use crate::protocol::AgentEvent;

/// One model of a walk, with what the loop needs to budget a request for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteStep {
    pub model_ref: String,
    pub context_tokens: usize,
    pub max_output_tokens: Option<u64>,
}

/// What a turn asks the route book.
#[derive(Debug, Clone)]
pub struct WalkAsk<'a> {
    pub session_id: &'a str,
    pub turn_id: &'a str,
    /// The Brain's model ref: a model or `route::<name>`.
    pub model_ref: &'a str,
    /// `fallbackModel`: a model, a route or empty.
    pub fallback_ref: &'a str,
    /// A task, a workflow run or a subagent: the reserve applies (routes.md section 6.2).
    pub unattended: bool,
    /// The folder the turn is for (routes.md section 12.6): an entry its provider rule refuses is left out.
    pub project: Option<&'a str>,
}

/// The models a turn may use now, in order.
#[derive(Debug, Clone, Default)]
pub struct Walk {
    pub steps: Vec<RouteStep>,
    /// Nothing can be used and the reasons are known (out of a limit, kept for the owner, cooling): the turn ends with this text.
    pub refuse: Option<String>,
    /// The first step is not the first candidate: why, for the owner (one notice).
    pub notice: Option<String>,
}

/// A turn of a session ended because every model it could ask was out of a limit (routes.md sections 3 and 6): what the route book
/// says, for a workflow that parks the task (workflows.md section 13.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitSeen {
    /// The earliest reset among the entries, when each of them has one.
    pub until: Option<chrono::DateTime<chrono::Utc>>,
    pub said: String,
}

/// The daemon's route book, as the loop sees it.
pub trait Routes: Send + Sync {
    /// The limit that ended the last turn of `session_id`, given up once. Default: the book does not know.
    fn limit_seen(&self, _session_id: &str) -> Option<LimitSeen> {
        None
    }
    fn walk(&self, ask: &WalkAsk<'_>) -> Walk;
    /// What `walk` would answer, with nothing recorded (side-question.md section 3). Default: the book does not say.
    fn peek(&self, _ask: &WalkAsk<'_>) -> Walk {
        Walk::default()
    }
    /// A request to `model_ref` failed in a way that moves the turn on (or ends it): the entry cools down. `moved_to`: the next step.
    fn failed(&self, session_id: &str, turn_id: &str, model_ref: &str, class: &str, moved_to: Option<&str>);
    /// A request to `model_ref` was answered: its cool-down is over.
    fn answered(&self, session_id: &str, turn_id: &str, model_ref: &str);
}

impl Agent {
    /// Where the routes are asked of (`Routes`). Unset: the walk is the config's fallback, once.
    pub fn set_routes(&self, routes: Arc<dyn Routes>) {
        *self.routes.lock().unwrap() = Some(routes);
    }

    /// The limit that ended a worker's turn, from the route book (once).
    pub fn limit_seen(&self, session_id: &str) -> Option<LimitSeen> {
        self.routes().and_then(|r| r.limit_seen(session_id))
    }

    pub(crate) fn routes(&self) -> Option<Arc<dyn Routes>> {
        self.routes.lock().unwrap().clone()
    }

    /// The start of a turn: the first usable step becomes the config's model, the others are the queue of this turn. A route that has
    /// nothing usable ends the turn here with the reasons, before any request.
    pub(crate) fn start_walk(&self, session_id: &str, turn_id: &str, config: &mut AgentConfig) -> anyhow::Result<VecDeque<RouteStep>> {
        self.side_chosen(session_id, &config.model_ref);
        let Some(routes) = self.routes() else {
            let old = (!config.fallback_model_ref.is_empty() && config.fallback_model_ref != config.model_ref)
                .then(|| RouteStep { model_ref: config.fallback_model_ref.clone(), context_tokens: config.fallback_context_tokens, max_output_tokens: config.fallback_max_output });
            return Ok(old.into_iter().collect());
        };
        let unattended = matches!(crate::model::current_source(), crate::model::CallSource::Task | crate::model::CallSource::Subagent);
        // The turn's folder (its scope, set from the session when the turn started).
        let project = crate::model::current_project();
        let walk = routes.walk(&WalkAsk { session_id, turn_id, model_ref: &config.model_ref, fallback_ref: &config.fallback_model_ref, unattended, project: project.as_deref() });
        let mut steps: VecDeque<RouteStep> = walk.steps.into();
        let Some(first) = steps.pop_front() else {
            // Nothing a route could say: the config as it is (the request fails with its own error).
            return match walk.refuse {
                Some(text) => Err(anyhow::anyhow!(text)),
                None => Ok(steps),
            };
        };
        if let Some(text) = walk.notice {
            let _ = self.events.send(AgentEvent::keyed_notice("warn", text, format!("route:{}", config.model_ref)).in_session(session_id));
        }
        config.model_ref = first.model_ref;
        config.context_tokens = first.context_tokens;
        if first.max_output_tokens.is_some() {
            config.options.max_output_tokens = first.max_output_tokens;
        }
        self.level_for_fallback(config);
        Ok(steps)
    }
}
