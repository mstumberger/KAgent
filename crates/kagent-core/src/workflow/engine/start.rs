//! Starting a run: plain, self build and candidate (moved from engine.rs).

use super::*;
use crate::agent::children::authority::{within, Authority};
use crate::audit::remote;

/// What a start carries beside its request.
pub(in crate::workflow) enum Extra {
    None,
    /// The run a backtest replays (workflows.md section 32.4).
    Replay(Box<super::super::backtest::Replay>),
    /// A graph flow, checked (flows.md section 2), and the parts that were approved with its start.
    Flow(Box<(super::super::flow::FlowDefinition, Option<std::collections::BTreeMap<String, String>>)>),
    /// A node of a flow's run starts it.
    Sub(Box<Parent>),
}

/// What a run a flow starts has of the flow's run.
pub(in crate::workflow) struct Parent {
    pub run: String,
    pub node: String,
    /// The run's name without the text of a node, which its goal can hold.
    pub title: String,
    /// What the flow has left of its run budget.
    pub cap: super::super::budget::Limits,
    /// The devices that wrote into the flow's run: what they said can stand in the goal.
    pub words: Vec<remote::RemoteOrigin>,
    /// What the owner approved with the start of the flow.
    pub approved: Option<std::collections::BTreeMap<String, String>>,
}

impl Engine {
    /// Start a run (workflows.md section 3).
    pub async fn start_run(self: &Arc<Self>, req: StartRequest) -> Result<Run, EngineError> {
        self.start_inner_on(req, None, None, None, None, Extra::None).await
    }

    /// `start_run` for a conversation that holds `limit` (`workflow_run`): a definition with a worker that holds more is refused
    /// (agents.md section 2c), tested on the definition the run starts with.
    pub async fn start_run_from(self: &Arc<Self>, req: StartRequest, limit: &Authority) -> Result<Run, EngineError> {
        self.start_inner_on(req, None, None, None, Some(limit), Extra::None).await
    }

    /// The first worker of `def` that holds more than `limit`, as the refusal that names it.
    pub fn worker_outside(&self, def: &Definition, limit: &Authority) -> Option<String> {
        super::super::pins::workers_of(def).iter().find_map(|w| {
            let held = match w.kind {
                Kind::Subagent => (self.profiles)(&w.profile).map(|p| p.authority()),
                Kind::Coder => self.agent.coder_profile(&w.profile).map(|p| p.authority()),
            };
            // A profile nobody knows is refused by the definition's own check.
            within(limit, &held?).err().map(|why| format!("not started: the worker '{}' of workflow '{}' {why}", w.profile, def.name))
        })
    }

    /// Start the self build of a ticket (factory.md section 10.7): the definition must work in worktrees, and the first task's worktree
    /// is on `self_branch` (`self/<key>-<slug>`, checked here by its pattern).
    pub async fn start_self_run(self: &Arc<Self>, req: StartRequest, self_branch: &str) -> Result<Run, EngineError> {
        if !super::super::worktree::valid_self_branch(self_branch) {
            return Err(EngineError::Invalid(format!("'{self_branch}' is not the branch of a self build")));
        }
        self.start_inner_on(req, None, Some(self_branch.to_string()), None, None, Extra::None).await
    }

    /// Are the most runs active that `workflows.maxRuns` allows?
    pub fn full(&self) -> bool {
        let active: Vec<Run> = self.list(None).into_iter().filter(|r| r.state.is_active()).collect();
        let own_place = |r: &&Run| !r.parent_run.as_ref().is_some_and(|p| active.iter().any(|a| a.id == *p));
        active.iter().filter(own_place).count() >= self.config().max_runs
    }

    /// Start a run that is a candidate of a comparison (workflows.md section 22): its own copy of the definition, the comparison's base.
    pub(in crate::workflow) async fn start_inner(self: &Arc<Self>, req: StartRequest, candidate: Option<super::super::compare::CandidateInit>) -> Result<Run, EngineError> {
        self.start_inner_on(req, candidate, None, None, None, Extra::None).await
    }

    pub(in crate::workflow) async fn start_inner_on(self: &Arc<Self>, req: StartRequest, candidate: Option<super::super::compare::CandidateInit>, self_branch: Option<String>, pinned: Option<super::super::rerun::Pinned>, limit: Option<&Authority>, extra: Extra) -> Result<Run, EngineError> {
        let (replay, started, parent) = match extra {
            Extra::None => (None, None, None),
            Extra::Replay(r) => (Some(*r), None, None),
            Extra::Flow(f) => (None, Some(*f), None),
            Extra::Sub(p) => (None, None, Some(*p)),
        };
        let (flow, approved) = started.map_or((None, None), |(f, parts)| (Some(f), parts));
        let mut def = match (&candidate, &pinned, &flow) {
            (_, _, Some(f)) => f.as_run_definition(),
            (_, Some(p), _) => p.definition.clone(),
            (Some(c), _, _) => c.definition.clone(),
            (None, None, None) => (self.definitions)(&req.workflow).map_err(|e| EngineError::Invalid(format!("workflow '{}': {e}", req.workflow)))?,
        };
        if let Some(event) = &req.event {
            event.check().map_err(EngineError::Invalid)?;
        }
        let team = def.has_team();
        for (role, model) in &req.models {
            let step = def.steps.iter_mut().find(|s| s.role.word() == role).ok_or_else(|| EngineError::Invalid(format!("models.{role}: the workflow has no {role} step")))?;
            if team && matches!(step.role, Role::Implementer | Role::Reviewer) {
                return Err(EngineError::Invalid(format!("models.{role}: the team decides who is the {role} (workflows.md section 26.1)")));
            }
            if step.worker.is_none() {
                return Err(EngineError::Invalid(format!("models.{role}: the {role} step has no worker")));
            }
            step.model = (!model.trim().is_empty()).then(|| model.trim().to_string());
        }
        let profiles = self.profiles.clone();
        let agent = self.agent.clone();
        // A replay runs no planner (section 32.4): its worker is not asked for today, here and in the checks below.
        let idle = replay.as_ref().and_then(|_| def.step(Role::Planner)).and_then(|s| s.worker.clone());
        let known = |kind: Kind, p: &str| match kind {
            _ if idle.as_ref().is_some_and(|w| w.kind == kind && w.profile == p) => true,
            Kind::Subagent => profiles(p).is_some(),
            Kind::Coder => agent.coder_profile(p).is_some(),
        };
        // A flow was checked by its own rules (`start_flow`): what is made from it is no workflow.
        if flow.is_none() {
            def.check(&known).map_err(EngineError::Invalid)?;
        }
        // A file can have changed since the flow was checked: what a flow starts has a run budget, its own or the flow's (flows.md section 2.7).
        if parent.as_ref().is_some_and(|p| p.cap.is_none()) && def.budget.run.is_none() {
            return Err(EngineError::Invalid(super::super::flow::no_budget(&def.name)));
        }
        if let Some(why) = limit.and_then(|h| self.worker_outside(&def, h)) {
            return Err(EngineError::Invalid(why));
        }
        // A push or pull request step needs the owner's switch (workflows.md section 30.3), also for a re-run of an older run.
        if let Some(why) = super::super::push_def::setting_problem(&def, &self.config().push) {
            return Err(EngineError::Invalid(why));
        }
        let mut working = def.clone();
        if replay.is_some() {
            working.steps.retain(|s| s.role != Role::Planner);
        }
        self.check_coders(&working)?;
        if self_branch.is_some() && !def.isolated() {
            return Err(EngineError::Invalid(format!("a self build runs only in a worktree: workflow {} works in the project's folder", def.name)));
        }
        // What the run runs with, written now and used by its workers (workflows.md section 28); a re-run carries the old run's.
        let (pins, carried) = match pinned {
            Some(p) => (p.pins, p.protected),
            None => (self.make_pins(&def), Vec::new()),
        };
        // A trigger starts the definition and the profiles the owner approved, under the settings of the approval, and no others
        // (triggers.md section 2, rule 4): tested here on the definition that runs and on the profiles recorded for the run.
        if let Some(t) = &req.trigger {
            let now = match &flow {
                Some(f) => self.flow_approval(f, req.project.trim()),
                None => self.approval(&def, req.project.trim()),
            };
            if now.hash != t.approved.hash || !now.covers(&pins) {
                return Err(EngineError::Invalid(now.changed_since(&t.approved.parts)));
            }
            if let Some(why) = super::super::approval::wider(self.agent.permissions().mode(), t.mode) {
                return Err(EngineError::Invalid(why));
            }
        }
        // The same for what a flow with approved parts starts later (flows.md section 3.3): a conflict, which holds the node.
        if let Some(why) = parent.as_ref().and_then(|p| p.approved.as_ref()).and_then(|a| self.changed_in_flow(&def, &pins, a)) {
            return Err(EngineError::Conflict(why));
        }
        let attended = req.attended;
        let goal = req.goal.trim().to_string();
        if goal.is_empty() || goal.chars().count() > MAX_GOAL_CHARS {
            return Err(EngineError::Invalid(format!("goal: 1 to {MAX_GOAL_CHARS} characters")));
        }
        let project = std::fs::canonicalize(req.project.trim()).ok().filter(|p| p.is_dir()).ok_or_else(|| EngineError::Invalid(format!("project: '{}' is not a folder", req.project)))?.to_string_lossy().to_string();
        // A replay starts at the recorded commit or not at all (workflows.md section 32.4).
        if let Some(r) = &replay {
            let (p, sha) = (project.clone(), r.base.sha.clone());
            if !def.isolated() || !tokio::task::spawn_blocking(move || super::super::worktree::has_commit(&p, &sha)).await.map_err(|e| EngineError::Failed(e.to_string()))? {
                return Err(EngineError::Invalid(super::super::backtest::gone_base(&r.base.sha)));
            }
        }
        // The project's provider rule (workflows.md section 21): the workers that run whatever the plan says are checked now.
        self.check_rule_at_start(&working, &project, Some(&pins))?;
        // The protected paths, copied now: the run enforces this copy, and it does not start when they cannot be read (section 31).
        let protected = super::super::protect::at_start(&def, carried, Utc::now());
        let base = super::super::protect_run::readable(&project, &super::super::protect::patterns(&protected)).await?;
        let protect_base = (!def.isolated()).then_some(base);
        // `isolation: worktree` needs a repository with a commit: nothing runs without worktrees behind the owner's back (section 13.6).
        if def.isolated() {
            let p = project.clone();
            tokio::task::spawn_blocking(move || super::super::worktree::inspect(&p)).await.map_err(|e| EngineError::Failed(e.to_string()))?.map_err(|e| EngineError::Invalid(format!("isolation: worktree: {e}")))?;
        }
        // Check commands not approved for this project: the owner is shown them, or an unattended start is refused (section 16.3).
        let pending = self.pending_checks(&def, &project, attended)?;
        // From here to the run's insertion no push is answered and no other start passes (section 30.6): an approval's check that no other
        // run of the project is active holds until its push ended.
        let _starts = self.push_lock.lock().await;
        // The push address, recorded now, before any worker runs (section 30.6): every push of the run goes there, or nowhere. Never while
        // another run of the project is active: its worker could have pointed the remote elsewhere a moment ago.
        let pushes = def.doing(super::super::definition::Do::Push).is_some() || def.doing(super::super::definition::Do::PullRequest).is_some();
        if pushes && self.list(Some(&project)).iter().any(|r| r.state.is_active()) {
            return Err(EngineError::Conflict("another run is working in this project: a run with a push step starts when it ended".into()));
        }
        let push_address = match def.doing(super::super::definition::Do::Push) {
            Some(_) => {
                let (p, remote) = (project.clone(), super::super::push_def::remote_of(&def).unwrap_or_else(|| "origin".into()));
                let rec = tokio::task::spawn_blocking(move || super::super::push::record(&p, &remote, None)).await.map_err(|e| EngineError::Failed(e.to_string()))?;
                Some(rec.map_err(|e| EngineError::Invalid(format!("the push step: {e}")))?)
            }
            None => None,
        };
        if flow.is_some() {
            self.check_starts(&def.name, attended)?;
        }
        let max = self.config().max_runs;
        // A run that a flow started uses the flow's place (flows.md section 2.7).
        if parent.is_none() && self.full() {
            return Err(EngineError::Conflict(format!("{max} runs are active already (workflows.maxRuns): wait for one to end, or stop one")));
        }
        let title = parent.as_ref().map_or_else(|| title_of(&goal), |p| p.title.clone());
        let mut meta = self.agent.store().create_with(&format!("Run: {title}"), SessionOrigin::Run, None).await.map_err(|e| EngineError::Failed(e.to_string()))?;
        meta.project = Some(project.clone());
        self.agent.store().save_meta(&meta).await.map_err(|e| EngineError::Failed(e.to_string()))?;
        let now = Utc::now();
        // A replay has its plan already: no planner runs and there is no plan gate.
        let planned = def.step(Role::Planner).is_some() && replay.is_none();
        let (base, plan, backtest) = match replay {
            Some(r) => (Some(r.base), Some(r.plan), Some(r.tag)),
            None => (candidate.as_ref().map(|c| c.base.clone()), (!planned).then(|| super::super::plan::single(&goal)), None),
        };
        let id = format!("run_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let pins = self.signed_pins(pins, &super::super::pins::Signed { id: &id, workflow: &def.name, project: &project, goal: &goal });
        let mut run = Run {
            id,
            workflow: def.name.clone(),
            definition: def,
            project,
            goal: goal.clone(),
            title,
            state: if !pending.is_empty() { RunState::AwaitingChecks } else if planned { RunState::Planning } else { RunState::Working },
            reason: String::new(),
            origin_session: req.origin_session.filter(|s| !s.is_empty()),
            run_session: meta.id,
            ticket: req.ticket.filter(|t| !t.trim().is_empty()),
            plan_summary: String::new(),
            tasks: Vec::new(),
            questions: Vec::new(),
            messages: Vec::new(),
            planner_session: None,
            feedback: None,
            rejections: 0,
            schedule: req.schedule.filter(|s| !s.is_empty()),
            report: String::new(),
            parked_until: None,
            planner_park: None,
            planner_parks: 0,
            base,
            stack: Vec::new(),
            conflicts: Default::default(),
            usage: Default::default(),
            planner_usage: Default::default(),
            pending_checks: pending,
            raised: Default::default(),
            cap: parent.as_ref().map(|p| p.cap).unwrap_or_default(),
            over: Vec::new(),
            warned: Vec::new(),
            compare: candidate.as_ref().map(|c| c.tag.clone()),
            joined: None,
            self_branch,
            pins: Some(pins),
            worker_sandbox: None, pushes: vec![], push_address,
            desk: req.desk,
            backtest,
            started_by: remote::current(),
            words: parent.as_ref().map(|p| p.words.clone()).unwrap_or_default(),
            protected,
            protect_base,
            trigger: req.trigger.map(|t| t.origin),
            event: req.event,
            flow: None,
            parent_run: parent.as_ref().map(|p| p.run.clone()),
            parent_node: parent.map(|p| p.node),
            created_at: now,
            updated_at: now,
        };
        if let Some(plan) = plan {
            run.plan_summary = plan.summary.clone();
            run.tasks = plan.tasks;
            // The one task without a planner is named after the goal: as the run is.
            if run.parent_run.is_some() {
                run.tasks.iter_mut().for_each(|t| t.title = run.title.clone());
            }
        }
        if let Some(f) = flow {
            let mut flow = super::super::flow::FlowRun::new(f, attended, now);
            flow.approved = approved;
            run.plan_summary = String::new();
            run.tasks = flow.tasks();
            run.flow = Some(flow);
        }
        self.store.save(&run).map_err(|e| EngineError::Failed(format!("the run cannot be saved: {e}")))?;
        let out = run.clone();
        self.insert_cell(run);
        // In the list first, asked then: a revoke in between is seen here, or finds the run there (behind.rs).
        if remote::is_out(&out.started_by) {
            let _ = self.stop_run_for(&out.id, remote::REVOKED).await;
            return Err(EngineError::Conflict(remote::REVOKED.into()));
        }
        self.announce(&out);
        if out.state == RunState::AwaitingChecks {
            self.needs_owner(&out.id, if out.flow.is_some() { "approve its check commands for this project: they run at the flow's check nodes, as you" } else { "approve its check commands for this project: they run after each round, as you, without a sandbox" });
        } else {
            self.spawn_driver(&out.id);
        }
        Ok(out)
    }
}
