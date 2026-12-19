//! The engine of workflow runs (workflows.md section 3): the runs of this daemon, their lifecycle (start, stop, pause,
//! continue, the owner's approval and decisions) and what the other files of this folder share: reading and changing a run
//! (always saved, then announced). The driver of a run is `drive.rs`, a task's loop `task.rs`, a worker's turn `worker.rs`,
//! questions and the mailbox `mailbox.rs`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use super::definition::{Definition, Kind, Role};
use super::model::{title_of, Run, RunState, Task};
use super::store::RunStore;
use crate::agent::children::Profile;
use crate::agent::Agent;
use crate::protocol::AgentEvent;
use crate::session::SessionOrigin;

/// The profile a name stands for (`None`: unknown).
pub type ProfileLookup = Arc<dyn Fn(&str) -> Option<Profile> + Send + Sync>;
/// The definition a workflow name stands for.
pub type DefinitionLookup = Arc<dyn Fn(&str) -> Result<Definition, String> + Send + Sync>;
/// The diff of a task's files in a project, as text (the reviewer's view); runs on a blocking thread.
pub type Differ = Arc<dyn Fn(&str, &[String]) -> String + Send + Sync>;

/// What time it is (tests inject one).
pub type Clock = Arc<dyn Fn() -> chrono::DateTime<Utc> + Send + Sync>;

pub const MAX_GOAL_CHARS: usize = 8_000;
/// Rejected plans before the run stops.
pub const MAX_REJECTIONS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    Invalid(String),
    NotFound(String),
    Conflict(String),
    Failed(String),
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::Invalid(m) | Self::NotFound(m) | Self::Conflict(m) | Self::Failed(m)) = self;
        f.write_str(m)
    }
}

impl std::error::Error for EngineError {}

pub(super) struct Cell {
    pub run: Mutex<Run>,
    pub wake: Notify,
    pub cancel: Mutex<CancellationToken>,
    pub driving: AtomicBool,
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Active runs at once (`workflows.maxRuns`).
    pub max_runs: usize,
    /// How long the Brain has to answer a worker's question before it goes to the owner.
    pub answer_wait: Duration,
    /// How long a blocking `ask` waits, and how long a message waits for a running worker.
    pub ask_wait: Duration,
    /// A parked task goes on by itself after the reset (`workflows.continueAfterLimit`).
    pub continue_after_limit: bool,
    /// The longest one sleep of the timer of a parked run: the clock is read again after it.
    pub park_chunk: Duration,
    /// `workflows.push` (workflows.md section 30.3): off by default; the engine refuses a push step while it is off.
    pub push: super::push_names::PushPolicy,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self { max_runs: 2, answer_wait: Duration::from_secs(120), ask_wait: Duration::from_secs(30 * 60), continue_after_limit: true, park_chunk: Duration::from_secs(300), push: Default::default() }
    }
}

pub struct StartRequest {
    pub workflow: String,
    pub project: String,
    pub goal: String,
    /// The conversation that starts it (the Brain that answers questions).
    pub origin_session: Option<String>,
    /// A ticket key to hang the run's tasks under (tickets.md section 9).
    pub ticket: Option<String>,
    /// A model ref per role word that replaces the definition's for this run.
    pub models: HashMap<String, String>,
    /// The id of the scheduled task that starts it (workflows.md section 12.4), else none.
    pub schedule: Option<String>,
    /// The owner can be shown a card now (the board, a chat or voice conversation). A schedule, Telegram, a task: false, and a run
    /// whose check commands are not approved does not start (workflows.md section 16.3).
    pub attended: bool,
}

pub struct Engine {
    pub(super) agent: Arc<Agent>,
    pub(super) store: RunStore,
    pub(super) cells: Mutex<HashMap<String, Arc<Cell>>>,
    /// Worker session -> (run id, task id; empty for the planner).
    pub(super) workers: Mutex<HashMap<String, (String, String)>>,
    pub(super) profiles: ProfileLookup,
    pub(super) definitions: DefinitionLookup,
    pub(super) differ: Mutex<Differ>,
    pub(super) cfg: Mutex<EngineConfig>,
    pub(super) clock: Mutex<Clock>,
    /// The owner's approvals of check commands (`<config>/check-approvals.json`); none: a run with checks does not start.
    pub(super) approvals: Mutex<Option<Arc<super::checks::ApprovalStore>>>,
    /// The seam where a check starts (workflows.md section 16.4): the direct runner until the sandbox of H9.
    pub(super) check_runner: Mutex<Arc<dyn super::checks::CheckRunner>>,
    /// The scorecard of facts per role and model (workflows.md section 18); none: nothing is recorded.
    pub(super) scorecard: Mutex<Option<Arc<super::scorecard::Scorecard>>>,
    /// Which workers run now, the requests in flight and what a budget stopped (workflows.md section 17).
    pub(super) gate: super::gate::GateState,
    /// This engine, for work started from a change of a run (the next candidate of a comparison, section 22.7).
    pub(super) me: std::sync::Weak<Engine>,
    /// The comparisons (workflows.md section 22) and where they are kept (`<data>/comparisons`).
    pub(super) comparisons: Mutex<HashMap<String, super::compare::Comparison>>,
    pub(super) compare_store: super::compare::CompareStore,
    /// One launch of candidates at a time.
    pub(super) compare_lock: tokio::sync::Mutex<()>,
    /// The daemon's decision on what a conversation may receive of a project (`visible.rs`); none: nothing is restricted.
    pub(super) content: Mutex<Option<Arc<crate::content_rule::ContentRules>>>,
    /// One join into a run's branch at a time (workflows.md section 26.5).
    pub(super) join_lock: tokio::sync::Mutex<()>,
    /// One push at a time (workflows.md section 30.8).
    pub(super) push_lock: tokio::sync::Mutex<()>,
    /// The own-window guard's source of this engine's waiting push and pull request cards (`push_run.rs`).
    pub(super) waiting_guard: Arc<crate::platform::own_window::Standing>,
    /// The key the pins of the runs are signed with (rerun.rs).
    pub(super) pin_key: Mutex<Option<Vec<u8>>>,
}

impl Engine {
    pub fn new(agent: Arc<Agent>, dir: impl Into<PathBuf>, profiles: ProfileLookup, definitions: DefinitionLookup) -> Arc<Self> {
        let dir: PathBuf = dir.into();
        let compare_dir = dir.parent().map_or_else(|| dir.join("comparisons"), |p| p.join("comparisons"));
        let engine = Arc::new_cyclic(|me| Self {
            me: me.clone(),
            comparisons: Mutex::new(HashMap::new()),
            compare_store: super::compare::CompareStore::new(compare_dir),
            compare_lock: tokio::sync::Mutex::new(()),
            content: Mutex::new(None),
            join_lock: tokio::sync::Mutex::new(()),
            push_lock: tokio::sync::Mutex::new(()),
            waiting_guard: {
                let me = me.clone();
                Arc::new(move || me.upgrade().map(|e: Arc<Engine>| e.waiting_cards()).unwrap_or_default())
            },
            pin_key: Mutex::new(None),
            agent: agent.clone(),
            store: RunStore::new(dir),
            cells: Mutex::new(HashMap::new()),
            workers: Mutex::new(HashMap::new()),
            profiles,
            definitions,
            differ: Mutex::new(Arc::new(super::git::diff)),
            cfg: Mutex::new(EngineConfig::default()),
            clock: Mutex::new(Arc::new(Utc::now)),
            approvals: Mutex::new(None),
            check_runner: Mutex::new(Arc::new(super::checks::SandboxRunner::default())),
            scorecard: Mutex::new(None),
            gate: Default::default(),
        });
        engine.install_gate();
        crate::platform::own_window::add_standing(&engine.waiting_guard);
        // What the workers' answers said is counted against their run and task (workflows.md section 14).
        let weak = Arc::downgrade(&engine);
        agent.set_usage_tap(Arc::new(move |session, reported| {
            if let Some(engine) = weak.upgrade() {
                engine.count(session, reported);
            }
        }));
        engine
    }

    /// Attach the scorecard: the rows of every run that ends from now on are recorded in it.
    pub fn set_scorecard(&self, scorecard: Arc<super::scorecard::Scorecard>) {
        *self.scorecard.lock().unwrap() = Some(scorecard);
    }

    pub fn scorecard(&self) -> Option<Arc<super::scorecard::Scorecard>> {
        self.scorecard.lock().unwrap().clone()
    }

    /// Once per data folder: rows for the stored runs that ended before scorecards existed (workflows.md section 18.8). The marker file stays after
    /// the owner's Reset, so a Reset is never undone by the next start. How many rows were added; nothing without a scorecard or after the first time.
    pub fn backfill_scorecard(&self) -> usize {
        let Some(sc) = self.scorecard() else { return 0 };
        let marker = sc.path().with_extension("backfilled");
        if marker.exists() {
            return 0;
        }
        let (runs, _) = self.store.load_all();
        let added = sc.backfill(&runs);
        if let Err(e) = crate::atomic::write(&marker, format!("{} rows from {} runs\n", added, runs.len()).as_bytes()) {
            tracing::warn!("the scorecard backfill could not be marked as done: {e}");
        }
        added
    }

    /// The scorecard as the text of `workflow_status` (read only), for a workflow and a window of days.
    pub fn scorecard_text(&self, workflow: Option<String>, days: Option<u32>) -> String {
        self.scorecard_text_in(None, workflow, days)
    }

    /// As `scorecard_text`, for the turn of `session`: rows of runs it may not receive are left out (routes.md section 12.11). A row of
    /// a run that is gone cannot be attributed to a project and stays: it holds counts and names of workers and models only.
    pub fn scorecard_text_in(&self, session: Option<&str>, workflow: Option<String>, days: Option<u32>) -> String {
        let Some(sc) = self.scorecard() else { return "There is no scorecard on this daemon.\n".into() };
        let (mut rows, _) = sc.snapshot();
        if let Some(session) = session {
            rows.retain(|r| self.get(&r.run).is_none_or(|run| self.may_receive_run(session, &run.project)));
        }
        let filter = super::scorecard::Filter { workflow: workflow.filter(|w| !w.trim().is_empty()), days: days.filter(|d| (1..=3650).contains(d)), by_class: true, comparison: super::scorecard::Mix::Exclude };
        super::scorecard::table(&super::scorecard::groups(&rows, &filter, self.now().timestamp()))
    }

    pub fn set_config(&self, cfg: EngineConfig) {
        *self.cfg.lock().unwrap() = cfg;
    }

    pub fn config(&self) -> EngineConfig {
        self.cfg.lock().unwrap().clone()
    }

    /// The definition of a workflow by name.
    pub fn definition(&self, name: &str) -> Result<Definition, String> {
        (self.definitions)(name)
    }

    pub fn set_differ(&self, differ: Differ) {
        *self.differ.lock().unwrap() = differ;
    }

    pub fn agent(&self) -> &Arc<Agent> {
        &self.agent
    }

    pub(super) fn cell(&self, id: &str) -> Result<Arc<Cell>, EngineError> {
        self.cells.lock().unwrap().get(id).cloned().ok_or_else(|| EngineError::NotFound(format!("no run '{id}'")))
    }

    pub fn get(&self, id: &str) -> Option<Run> {
        self.cell(id).ok().map(|c| c.run.lock().unwrap().clone())
    }

    /// Every run, newest first; with `project`, only that folder's.
    pub fn list(&self, project: Option<&str>) -> Vec<Run> {
        let mut runs: Vec<Run> = self.cells.lock().unwrap().values().map(|c| c.run.lock().unwrap().clone()).filter(|r| project.is_none_or(|p| r.project == p)).collect();
        runs.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
        runs
    }

    /// Change a run, save it, announce it. The closure runs under the run's lock.
    pub(super) fn modify<R>(&self, id: &str, f: impl FnOnce(&mut Run) -> R) -> Result<R, EngineError> {
        self.modify_if(id, None, f).map(|r| r.expect("no token, so it applies"))
    }

    /// As `modify`, but nothing happens (`Ok(None)`) when `cancel` was cancelled or the run ended: the check is made under
    /// the run's lock, so a stop that came first is never overwritten by a worker that finished a moment later.
    pub(super) fn modify_if<R>(&self, id: &str, cancel: Option<&CancellationToken>, f: impl FnOnce(&mut Run) -> R) -> Result<Option<R>, EngineError> {
        let cell = self.cell(id)?;
        let (out, snapshot, warnings) = {
            let mut run = cell.run.lock().unwrap();
            if cancel.is_some() && (cancel.is_some_and(|c| c.is_cancelled()) || run.state.is_final()) {
                return Ok(None);
            }
            let out = f(&mut run);
            super::attempts::sync_attempts(&mut run, self.now());
            run.parked_until = run.earliest_park();
            run.updated_at = Utc::now();
            // The thresholds the counts crossed (section 17.12) are recorded with the state they were made from.
            let warnings = super::budget_warn::collect(&mut run, &|r, t| self.used_now(r, t));
            if let Err(e) = self.store.save(&run) {
                tracing::warn!(run = %run.id, "the run could not be saved: {e}");
            }
            // A run that ended adds its facts to the scorecard (workflows.md section 18.1); the same rows again write nothing.
            if run.state.is_final() {
                if let Some(sc) = self.scorecard() {
                    sc.record_run(&run);
                }
            }
            (out, run.clone(), warnings)
        };
        self.announce(&snapshot);
        self.send_warnings(&snapshot, warnings);
        // A candidate that no longer holds a slot lets the next one of its comparison start (workflows.md section 22.7).
        if snapshot.compare.is_some() && !snapshot.state.is_active() {
            self.kick_comparisons();
        }
        Ok(Some(out))
    }

    pub(super) fn announce(&self, run: &Run) {
        let (done, total) = run.counts();
        self.agent.emit(AgentEvent::RunUpdated { run_id: run.id.clone(), project: run.project.clone(), state: state_word(run.state), done, total });
    }

    /// Set a task's fields; false when the run was stopped meanwhile.
    pub(super) fn set_task(&self, id: &str, task: &str, cancel: &CancellationToken, f: impl FnOnce(&mut Task)) -> bool {
        self.modify_if(id, Some(cancel), |run| run.task_mut(task).map(f).is_some()).ok().flatten().unwrap_or(false)
    }

    /// Load the runs of the folder at daemon start (workflows.md section 3.5): a run that was planning or working comes back
    /// paused, never continuing by itself. How many runs were read.
    pub fn recover(self: &Arc<Self>) -> usize {
        let (runs, _) = self.store.load_all();
        let n = runs.len();
        self.recover_comparisons();
        for mut run in runs {
            if matches!(run.state, RunState::Planning | RunState::Working) {
                run.state = RunState::Paused;
                run.reason = "the daemon restarted".into();
                run.updated_at = Utc::now();
                // The workers died with the daemon: their attempts were cut off (workflows.md section 15.2); Continue opens the next.
                Engine::cut_attempts(&mut run, "restarted", "the daemon restarted", true, Utc::now());
                if let Err(e) = self.store.save(&run) {
                    tracing::warn!(run = %run.id, "the run could not be saved: {e}");
                }
            }
            let parked = run.state == RunState::Parked;
            let id = run.id.clone();
            self.insert_cell(run);
            // A parked run keeps its wake-up: its driver (and so its timer) starts again (workflows.md section 13.5).
            if parked {
                self.spawn_driver(&id);
            }
        }
        n
    }

    fn insert_cell(&self, run: Run) -> Arc<Cell> {
        let cell = Arc::new(Cell { run: Mutex::new(run.clone()), wake: Notify::new(), cancel: Mutex::new(CancellationToken::new()), driving: AtomicBool::new(false) });
        self.cells.lock().unwrap().insert(run.id.clone(), cell.clone());
        cell
    }

    /// Start a run (workflows.md section 3).
    pub async fn start_run(self: &Arc<Self>, req: StartRequest) -> Result<Run, EngineError> {
        self.start_inner_on(req, None, None, None).await
    }

    /// Start the self build of a ticket (factory.md section 10.7): the definition must work in worktrees, and the first task's worktree
    /// is on `self_branch` (`self/<key>-<slug>`, checked here by its pattern).
    pub async fn start_self_run(self: &Arc<Self>, req: StartRequest, self_branch: &str) -> Result<Run, EngineError> {
        if !super::worktree::valid_self_branch(self_branch) {
            return Err(EngineError::Invalid(format!("'{self_branch}' is not the branch of a self build")));
        }
        self.start_inner_on(req, None, Some(self_branch.to_string()), None).await
    }

    /// Start a run that is a candidate of a comparison (workflows.md section 22): its own copy of the definition, the comparison's base.
    pub(super) async fn start_inner(self: &Arc<Self>, req: StartRequest, candidate: Option<super::compare::CandidateInit>) -> Result<Run, EngineError> {
        self.start_inner_on(req, candidate, None, None).await
    }

    pub(super) async fn start_inner_on(self: &Arc<Self>, req: StartRequest, candidate: Option<super::compare::CandidateInit>, self_branch: Option<String>, pinned: Option<super::rerun::Pinned>) -> Result<Run, EngineError> {
        let mut def = match (&candidate, &pinned) {
            (_, Some(p)) => p.definition.clone(),
            (Some(c), _) => c.definition.clone(),
            (None, None) => (self.definitions)(&req.workflow).map_err(|e| EngineError::Invalid(format!("workflow '{}': {e}", req.workflow)))?,
        };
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
        def.check(&|kind, p| match kind {
            Kind::Subagent => profiles(p).is_some(),
            Kind::Coder => agent.coder_profile(p).is_some(),
        })
        .map_err(EngineError::Invalid)?;
        // A push or pull request step needs the owner's switch (workflows.md section 30.3), also for a re-run of an older run.
        if let Some(why) = super::push_def::setting_problem(&def, &self.config().push) {
            return Err(EngineError::Invalid(why));
        }
        self.check_coders(&def)?;
        if self_branch.is_some() && !def.isolated() {
            return Err(EngineError::Invalid(format!("a self build runs only in a worktree: workflow {} works in the project's folder", def.name)));
        }
        // What the run runs with, written now and used by its workers (workflows.md section 28); a re-run carries the old run's.
        let pins = match pinned {
            Some(p) => p.pins,
            None => self.make_pins(&def),
        };
        let attended = req.attended;
        let goal = req.goal.trim().to_string();
        if goal.is_empty() || goal.chars().count() > MAX_GOAL_CHARS {
            return Err(EngineError::Invalid(format!("goal: 1 to {MAX_GOAL_CHARS} characters")));
        }
        let project = std::fs::canonicalize(req.project.trim()).ok().filter(|p| p.is_dir()).ok_or_else(|| EngineError::Invalid(format!("project: '{}' is not a folder", req.project)))?.to_string_lossy().to_string();
        // The project's provider rule (workflows.md section 21): the workers that run whatever the plan says are checked now.
        self.check_rule_at_start(&def, &project, Some(&pins))?;
        // `isolation: worktree` needs a repository with a commit: nothing runs without worktrees behind the owner's back (section 13.6).
        if def.isolated() {
            let p = project.clone();
            tokio::task::spawn_blocking(move || super::worktree::inspect(&p)).await.map_err(|e| EngineError::Failed(e.to_string()))?.map_err(|e| EngineError::Invalid(format!("isolation: worktree: {e}")))?;
        }
        // Check commands not approved for this project: the owner is shown them, or an unattended start is refused (section 16.3).
        let pending = self.pending_checks(&def, &project, attended)?;
        // From here to the run's insertion no push is answered and no other start passes (section 30.6): an approval's check that no other
        // run of the project is active holds until its push ended.
        let _starts = self.push_lock.lock().await;
        // The push address, recorded now, before any worker runs (section 30.6): every push of the run goes there, or nowhere. Never while
        // another run of the project is active: its worker could have pointed the remote elsewhere a moment ago.
        let pushes = def.doing(super::definition::Do::Push).is_some() || def.doing(super::definition::Do::PullRequest).is_some();
        if pushes && self.list(Some(&project)).iter().any(|r| r.state.is_active()) {
            return Err(EngineError::Conflict("another run is working in this project: a run with a push step starts when it ended".into()));
        }
        let push_address = match def.doing(super::definition::Do::Push) {
            Some(_) => {
                let (p, remote) = (project.clone(), super::push_def::remote_of(&def).unwrap_or_else(|| "origin".into()));
                let rec = tokio::task::spawn_blocking(move || super::push::record(&p, &remote, None)).await.map_err(|e| EngineError::Failed(e.to_string()))?;
                Some(rec.map_err(|e| EngineError::Invalid(format!("the push step: {e}")))?)
            }
            None => None,
        };
        let max = self.config().max_runs;
        if self.list(None).iter().filter(|r| r.state.is_active()).count() >= max {
            return Err(EngineError::Conflict(format!("{max} runs are active already (workflows.maxRuns): wait for one to end, or stop one")));
        }
        let title = title_of(&goal);
        let mut meta = self.agent.store().create_with(&format!("Run: {title}"), SessionOrigin::Run, None).await.map_err(|e| EngineError::Failed(e.to_string()))?;
        meta.project = Some(project.clone());
        self.agent.store().save_meta(&meta).await.map_err(|e| EngineError::Failed(e.to_string()))?;
        let now = Utc::now();
        let planned = def.step(Role::Planner).is_some();
        let id = format!("run_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let pins = self.signed_pins(pins, &super::pins::Signed { id: &id, workflow: &def.name, project: &project, goal: &goal });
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
            base: candidate.as_ref().map(|c| c.base.clone()),
            stack: Vec::new(),
            conflicts: Default::default(),
            usage: Default::default(),
            planner_usage: Default::default(),
            pending_checks: pending,
            raised: Default::default(),
            over: Vec::new(),
            warned: Vec::new(),
            compare: candidate.as_ref().map(|c| c.tag.clone()),
            joined: None,
            self_branch,
            pins: Some(pins),
            worker_sandbox: None, pushes: vec![], push_address,
            created_at: now,
            updated_at: now,
        };
        if !planned {
            let plan = super::plan::single(&goal);
            run.plan_summary = plan.summary.clone();
            run.tasks = plan.tasks;
        }
        self.store.save(&run).map_err(|e| EngineError::Failed(format!("the run cannot be saved: {e}")))?;
        let out = run.clone();
        self.insert_cell(run);
        self.announce(&out);
        if out.state == RunState::AwaitingChecks {
            self.needs_owner(&out.id, "approve its check commands for this project: they run after each round, as you, without a sandbox");
        } else {
            self.spawn_driver(&out.id);
        }
        Ok(out)
    }

}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    MoreRound,
    Accept,
    Drop,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskEdit {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    /// The owner's class for the task: exactly `routine` or `hard` (workflows.md section 19.4).
    #[serde(default)]
    pub class: Option<String>,
    /// The owner's member of the team for the task: exactly a name of the roster (workflows.md section 26.3).
    #[serde(default)]
    pub assignee: Option<String>,
}

pub fn state_word(state: RunState) -> String {
    serde_json::to_value(state).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}
