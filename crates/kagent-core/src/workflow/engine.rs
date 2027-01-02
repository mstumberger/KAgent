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
    /// One look at the protected paths of the run at a time: a pattern is added with its base, or not yet (workflows.md section 31.3).
    pub protect: tokio::sync::Mutex<()>,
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
    /// `workflows.backtest.minFreeGb` (workflows.md section 32.5): under it a backtest waits before a replay.
    pub backtest_min_free_gb: u32,
    /// `workflows.push` (workflows.md section 30.3): off by default; the engine refuses a push step while it is off.
    pub push: super::push_names::PushPolicy,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self { max_runs: 2, answer_wait: Duration::from_secs(120), ask_wait: Duration::from_secs(30 * 60), continue_after_limit: true, park_chunk: Duration::from_secs(300), backtest_min_free_gb: 60, push: Default::default() }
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
    /// The desk starts it: the build of a ticket the owner said go to (factory.md section 5.6). Only `Desk::go` sets it.
    pub desk: bool,
    /// The trigger that starts it, with what the owner approved (triggers.md section 2): another definition or profile does not start.
    pub trigger: Option<TriggerStart>,
    /// The event it is about, a closed record (triggers.md section 3): data for the workers, fenced.
    pub event: Option<super::event::Event>,
}

pub struct TriggerStart {
    pub origin: super::event::RunTrigger,
    pub approved: super::approval::Approval,
    /// The permission mode at the approval: a wider one now starts nothing.
    pub mode: crate::permission::PermissionMode,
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
    /// The evaluation sets (workflows.md section 32), `<data>/evalsets`.
    pub(super) evalsets: super::evalset::EvalSets,
    /// One change of the sets at a time.
    pub(super) sets_lock: Mutex<()>,
    /// The backtests (workflows.md section 32) and where they are kept (`<data>/backtests`); one step of them at a time.
    pub(super) backtests: Mutex<HashMap<String, super::backtest::Backtest>>,
    pub(super) backtest_store: super::backtest::BacktestStore,
    pub(super) backtest_lock: tokio::sync::Mutex<()>,
    /// What says how much space is free (tests give their own).
    pub(super) disk: Mutex<Arc<dyn super::backtest::DiskFree>>,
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
    /// What is cut from a worker's first request before it is kept (33.3); none: nothing is kept.
    pub(super) prompt_filter: Mutex<Option<super::prompt_log::PromptFilter>>,
    /// The graph flows of the owner (flows.md section 2); none: none can be started.
    pub(super) flows: Mutex<Option<super::flow::FlowLookup>>,
    /// The skills a flow's nodes may name (flows.md section 3.6); none: there are none.
    pub(super) skills: Mutex<Option<super::flow::SkillLookup>>,
}

impl Engine {
    pub fn new(agent: Arc<Agent>, dir: impl Into<PathBuf>, profiles: ProfileLookup, definitions: DefinitionLookup) -> Arc<Self> {
        let dir: PathBuf = dir.into();
        let compare_dir = dir.parent().map_or_else(|| dir.join("comparisons"), |p| p.join("comparisons"));
        let sets_dir = dir.parent().map_or_else(|| dir.join("evalsets"), |p| p.join("evalsets"));
        let backtest_dir = dir.parent().map_or_else(|| dir.join("backtests"), |p| p.join("backtests"));
        let engine = Arc::new_cyclic(|me| Self {
            me: me.clone(),
            comparisons: Mutex::new(HashMap::new()),
            compare_store: super::compare::CompareStore::new(compare_dir),
            compare_lock: tokio::sync::Mutex::new(()),
            evalsets: super::evalset::EvalSets::new(sets_dir),
            sets_lock: Mutex::new(()),
            backtests: Mutex::new(HashMap::new()),
            backtest_store: super::backtest::BacktestStore::new(backtest_dir),
            backtest_lock: tokio::sync::Mutex::new(()),
            disk: Mutex::new(Arc::new(super::backtest::Df)),
            content: Mutex::new(None),
            join_lock: tokio::sync::Mutex::new(()),
            push_lock: tokio::sync::Mutex::new(()),
            waiting_guard: {
                let me = me.clone();
                Arc::new(move || me.upgrade().map(|e: Arc<Engine>| e.waiting_cards()).unwrap_or_default())
            },
            pin_key: Mutex::new(None),
            prompt_filter: Mutex::new(None),
            flows: Mutex::new(None),
            skills: Mutex::new(None),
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

    pub fn set_disk(&self, disk: Arc<dyn super::backtest::DiskFree>) {
        *self.disk.lock().unwrap() = disk;
    }

    pub fn disk_free(&self) -> Arc<dyn super::backtest::DiskFree> {
        self.disk.lock().unwrap().clone()
    }

    pub fn evalset_names(&self) -> Result<Vec<String>, String> {
        self.evalsets.names()
    }

    /// Every revision of a set, oldest first.
    pub fn evalset_revisions(&self, name: &str) -> Result<Vec<super::evalset::Revision>, String> {
        self.evalsets.revisions(name)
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
            super::flow::settle(&mut run, self.now());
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
        // The flow that waits for this run looks at it.
        if let Some(parent) = snapshot.parent_run.as_deref().and_then(|p| self.cell(p).ok()) {
            parent.wake.notify_one();
        }
        // A candidate that no longer holds a slot lets the next one of its comparison start (workflows.md section 22.7).
        if snapshot.compare.is_some() && !snapshot.state.is_active() {
            self.kick_comparisons();
        }
        // The same for a backtest, which waits for its replay to end or for a slot (workflows.md section 32.5).
        if !snapshot.state.is_active() {
            self.kick_backtests();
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
        self.recover_backtests();
        // The flows that are not over: each comes back paused, and with it what it started, also when that was parked (flows.md section 2.5).
        let flows: std::collections::HashSet<String> = runs.iter().filter(|r| r.flow.is_some() && !r.state.is_final()).map(|r| r.id.clone()).collect();
        for mut run in runs {
            let of_a_flow = run.state == RunState::Parked && run.parent_run.as_ref().is_some_and(|p| flows.contains(p));
            if of_a_flow {
                run.planner_park = None;
            }
            if of_a_flow || matches!(run.state, RunState::Planning | RunState::Working) {
                run.state = RunState::Paused;
                run.reason = "the daemon restarted".into();
                run.updated_at = Utc::now();
                // The workers died with the daemon: their attempts were cut off (workflows.md section 15.2); Continue opens the next.
                Engine::cut_attempts(&mut run, "restarted", "the daemon restarted", true, Utc::now());
                if let Err(e) = self.store.save(&run) {
                    tracing::warn!(run = %run.id, "the run could not be saved: {e}");
                }
            }
            // A run of a Paired device waits for `adopt` (behind.rs): the device may be out since.
            let parked = run.state == RunState::Parked && run.started_by.is_none();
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
        let cell = Arc::new(Cell { run: Mutex::new(run.clone()), wake: Notify::new(), cancel: Mutex::new(CancellationToken::new()), driving: AtomicBool::new(false), protect: tokio::sync::Mutex::new(()) });
        self.cells.lock().unwrap().insert(run.id.clone(), cell.clone());
        cell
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

mod origin;
mod scorecard;
mod start;
pub(super) use start::{Extra, Parent};
