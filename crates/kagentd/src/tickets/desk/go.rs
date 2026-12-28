//! The owner's go (factory.md sections 5.6 to 5.8, security work): only the owner, bound to the plan he read, starts the build; and
//! his Ask for changes and Drop. Every other caller is refused here, at execution, whatever reached this function.

use std::sync::Arc;

use kagent_core::workflow::definition::{Kind as WorkerKind, Role};
use kagent_core::workflow::{Engine, EngineError, StartRequest};

use super::queue::WaitingGo;
use super::settings::Build;
use super::{brief, store::Phase, Desk, DeskError, Trigger, View};
use crate::tickets::{By, Kind, State, Update};

/// The shipped workflow of a ticket's build (workflows.md section 2): Claude Code implements in a worktree, a subagent reviews.
pub const BUILD_WORKFLOW: &str = "implement-review-ticket";
/// The shipped workflow of a team build (factory.md section 7, workflows.md section 26): `desk.teamWorkflow`'s default.
pub const TEAM_WORKFLOW: &str = "team-ticket";

/// Is this run the build of a ticket (factory.md section 5.6)? The go records it on the run, whatever the workflow is called. A run without
/// the record (older than it, or a run with a ticket started by hand) still counts by the single build's name or a team, so it never ends
/// its ticket as `done`.
pub fn is_build(run: &kagent_core::workflow::Run) -> bool {
    run.ticket.is_some() && (run.desk || run.workflow == BUILD_WORKFLOW || run.definition.has_team())
}
pub const ONLY_OWNER: &str = "only the owner says go, in the window";
pub const STALE: &str = "the ticket or the plan changed after you read it: read it again";
pub const NEEDS_CLICK: &str = "this ticket needs your click in the window";
pub const MAX_CHANGES: usize = 2000;

/// Who asks for the go. Only the two of the owner can get past the first line of `go`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Caller {
    /// The owner's click in the window (the owner's token on the route).
    OwnerWindow,
    /// The owner's own words by voice (part 5 wires it; section 5.8).
    OwnerVoice,
    /// A chat model's tool call.
    Model,
    /// A worker of a run (a subagent's tool call).
    Worker,
    /// An outside agent (`/api/agent/*`, its MCP server).
    OutsideAgent,
    /// The self queue's schedule (factory.md section 10.2): it plans and never builds.
    Schedule,
}

/// A ticket marked security is built by Claude Code alone, on the owner's click (factory.md section 10.6).
pub const SECURITY_ALONE: &str = "a ticket marked security is built by Claude Code alone, on your click";
/// Without the self queue's bar a self ticket is not built (factory.md section 10.7).
pub const NO_BAR: &str = "the bar of a self build is not running in this process: a self ticket is not built";

impl Desk {
    /// The engine a go starts the build in.
    pub fn attach_engine(&self, engine: Arc<Engine>) {
        let _ = self.engine.set(engine);
    }

    /// Start the build of `key` from the plan whose hash the owner read (factory.md section 5.6), as `desk.build` says.
    pub async fn go(&self, key: &str, plan_hash: &str, caller: Caller) -> Result<View, DeskError> {
        self.go_with(key, plan_hash, caller, None).await
    }

    /// The go with the owner's choice beside it (factory.md section 7.1): none follows `desk.build` (a go by voice always does).
    pub async fn go_with(&self, key: &str, plan_hash: &str, caller: Caller, build: Option<Build>) -> Result<View, DeskError> {
        self.go_checked(key, plan_hash, caller, build, false).await
    }

    /// A go that waited for a free run, made again (section 12.7): it must still wait, and the ticket must not be put away.
    pub(super) async fn go_again(&self, g: &WaitingGo) -> Result<View, DeskError> {
        self.go_checked(&g.key, &g.plan_hash, g.caller, g.build, true).await
    }

    async fn go_checked(&self, key: &str, plan_hash: &str, caller: Caller, build: Option<Build>, waited: bool) -> Result<View, DeskError> {
        if !matches!(caller, Caller::OwnerWindow | Caller::OwnerVoice) {
            return Err(DeskError::Forbidden(ONLY_OWNER.into()));
        }
        {
            let _guard = self.lock.lock().await;
            let t = self.tickets.get(key)?;
            let mut e = self.entry(key);
            if waited && (super::pump::put_away(t.state) || !self.queue.get().is_some_and(|q| q.go_waits(key))) {
                return Err(DeskError::Conflict(super::pump::gone(t.state)));
            }
            match t.kind {
                Some(Kind::Project | Kind::SelfWork) => {}
                Some(Kind::Machine) => return Err(DeskError::Conflict("a ticket for this computer is not built: a change its research recommends is made in chat with KAgent's own tools, each with its card".into())),
                _ => return Err(DeskError::Invalid("the desk builds tickets of kind project or self only".into())),
            }
            if e.phase != Phase::Planned {
                return Err(DeskError::Conflict(format!("no plan of {key} waits for a go (it is {})", e.phase.word())));
            }
            let plan = self.files.read_plan(&e).ok_or_else(|| DeskError::Conflict("the plan's file is gone: plan again".into()))?;
            let stored = e.plan_hash.clone().unwrap_or_default();
            let made_from = e.brief_hash.clone().unwrap_or_default();
            if plan_hash.is_empty() || plan_hash != stored || brief::plan_hash(&plan, &made_from) != stored || Self::brief_hash(&t) != made_from {
                return Err(DeskError::Stale(STALE.into()));
            }
            let security = e.security || t.labels.iter().any(|l| l == brief::SECURITY_LABEL);
            if caller == Caller::OwnerVoice && security {
                return Err(DeskError::Forbidden(NEEDS_CLICK.into()));
            }
            let engine = self.engine.get().ok_or_else(|| DeskError::Failed("the workflow engine is not running".into()))?;
            let project = t.project.clone().ok_or_else(|| DeskError::Invalid("the ticket has no project".into()))?;
            let config = self.config();
            // The choice sent with the go, then the ticket's, then the setting; by voice the ticket's, then the setting (section 10.6).
            let chosen = if caller == Caller::OwnerVoice { None } else { build };
            let build = chosen.or(e.build).unwrap_or(config.build);
            if security && build == Build::Team {
                return Err(DeskError::Conflict(SECURITY_ALONE.into()));
            }
            let (workflow, def) = match build {
                Build::Single => (BUILD_WORKFLOW.to_string(), engine.definition(BUILD_WORKFLOW).ok()),
                Build::Team => {
                    let name = config.team_workflow.clone();
                    let def = engine.definition(&name).map_err(|e| DeskError::Invalid(format!("desk.teamWorkflow '{name}': {e}")))?;
                    if !def.has_team() {
                        return Err(DeskError::Invalid(format!("desk.teamWorkflow '{name}' has no team: pick a workflow with a roster, or build with Claude Code alone")));
                    }
                    (name, Some(def))
                }
            };
            // The model of the single build (factory.md section 5.6), when its implementer is a coding agent; a team's members have their own.
            let (model, _) = super::recommend::build_model(&config, security, &plan);
            let coder = def.as_ref().and_then(|d| d.step(Role::Implementer)).and_then(|s| s.worker.as_ref()).is_some_and(|w| w.kind == WorkerKind::Coder);
            let models: std::collections::HashMap<String, String> = model.filter(|_| build == Build::Single && coder).map(|m| (Role::Implementer.word().to_string(), m)).into_iter().collect();
            // A self ticket goes through the bar of factory.md section 10.7: one at a time, the day's cap, worktrees only, the daemon's checkout.
            let self_bar = if t.kind == Some(Kind::SelfWork) {
                let bar = self.self_bar.get().cloned().ok_or_else(|| DeskError::Conflict(NO_BAR.into()))?;
                let def = def.ok_or_else(|| DeskError::Invalid(format!("workflow {workflow} cannot be read")))?;
                let branch = bar.before(&t, &def)?;
                Some((bar, branch))
            } else {
                None
            };
            let req = StartRequest { workflow: workflow.clone(), project, goal: brief::build_goal(&t, e.round, &plan), origin_session: None, ticket: Some(key.to_string()), models, schedule: None, attended: true, desk: true, trigger: None, event: None };
            let started = match &self_bar {
                Some((_, branch)) => engine.start_self_run(req, branch).await,
                None => engine.start_run(req).await,
            };
            let run = match started {
                Ok(run) => run,
                // The most runs are active: the Go waits, bound to its plan, and is made again in full (section 12.7).
                Err(EngineError::Conflict(m)) if engine.full() => {
                    let go = WaitingGo { key: key.into(), plan_hash: plan_hash.into(), caller, build: Some(build), at: chrono::Utc::now() };
                    if self.keep_go(go, &mut e, &m)? {
                        drop(_guard);
                        return self.view(key);
                    }
                    return Err(DeskError::Conflict(m));
                }
                Err(EngineError::Invalid(m)) => return Err(DeskError::Invalid(m)),
                Err(EngineError::NotFound(m)) => return Err(DeskError::NotFound(m)),
                Err(EngineError::Conflict(m)) => return Err(DeskError::Conflict(m)),
                Err(EngineError::Failed(m)) => return Err(DeskError::Failed(m)),
            };
            if let Some((bar, _)) = &self_bar {
                bar.started(key, &run);
            }
            e.phase = Phase::Building;
            e.build_run = Some(run.id.clone());
            e.after_build = None;
            e.reason.clear();
            self.save(&mut e, None)?;
            self.forget_go(key);
            let how = if caller == Caller::OwnerVoice { "by voice" } else { "in the window" };
            let with = if build == Build::Team { format!(" with the team ({workflow})") } else { String::new() };
            let note = format!("Go by the owner ({how}): run {} builds plan {}{with}.", run.id, e.round);
            if let Err(err) = self.tickets.update(key, Update { note: Some(note), ..Default::default() }, By::Owner) {
                tracing::warn!(key, "the go's note was not written: {}", err.message());
            }
        }
        self.view(key)
    }

    /// Who builds this ticket (factory.md section 10.6): the owner's choice, kept on the ticket's desk state.
    pub async fn set_build(&self, key: &str, build: Build) -> Result<View, DeskError> {
        {
            let _guard = self.lock.lock().await;
            self.tickets.get(key)?;
            let mut e = self.entry(key);
            e.build = Some(build);
            self.save(&mut e, None)?;
        }
        self.view(key)
    }

    /// Ask for changes (factory.md section 5.7): the owner's words as his note, then a new plan round.
    pub async fn changes(&self, key: &str, text: &str) -> Result<View, DeskError> {
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MAX_CHANGES {
            return Err(DeskError::Invalid(format!("text: 1 to {MAX_CHANGES} characters, the changes you want")));
        }
        let e = self.entry(key);
        if e.phase != Phase::Planned {
            return Err(DeskError::Conflict(format!("no plan of {key} to change (it is {})", e.phase.word())));
        }
        // The cap first: the owner's note changes the brief, so a round that cannot start must not leave the plan stale.
        let (used, cap) = (self.files.count(self.today()), self.config().plans_per_day);
        if used >= cap {
            return Err(DeskError::Conflict(format!("{used} plan runs today, the most desk.plansPerDay allows: ask again tomorrow, or raise the cap.")));
        }
        self.tickets.update(key, Update { note: Some(format!("Changes asked for plan {}: {text}", e.round)), ..Default::default() }, By::Owner)?;
        self.start(key, Trigger::Click, Some(text.to_string())).await?;
        self.view(key)
    }

    /// Drop (factory.md section 5.7): a plan run going on is stopped, the ticket is dropped; a build is stopped on its board first.
    pub async fn drop_ticket(&self, key: &str) -> Result<View, DeskError> {
        {
            let _guard = self.lock.lock().await;
            self.tickets.get(key)?;
            let mut e = self.entry(key);
            match e.phase {
                Phase::Dropped => return Err(DeskError::Conflict(format!("{key} was dropped already"))),
                Phase::Building => return Err(DeskError::Conflict(format!("{key} is being built: stop run {} on its board first", e.build_run.clone().unwrap_or_default()))),
                _ => {}
            }
            if let (Phase::Planning, Some(session), Some(run)) = (e.phase, e.plan_session.clone(), e.plan_run.clone()) {
                let _ = self.agent.cancel_child(&session, &run).await;
            }
            e.phase = Phase::Dropped;
            e.reason = "Dropped at the desk.".into();
            self.save(&mut e, None)?;
            self.forget_go(key);
            self.tickets.update(key, Update { state: Some(State::Dropped), note: Some("Dropped at the desk.".into()), ..Default::default() }, By::Owner)?;
        }
        self.view(key)
    }
}
