//! The engine's side of a budget (workflows.md section 17.3 and 17.4): which workers run now, the requests in flight, the gate that is
//! asked before each model request of a subagent, what a coder's stream has counted, and the stop of a worker that reached a limit.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};

use super::budget::{self, Hold, HoldKind, Moment, Scope, Used};
use super::definition::Role;
use super::engine::Engine;
use super::model::Run;
use super::usage::{Reported, MAX_TOKENS};
use crate::agent::{Permit, Streamed};

/// A worker that runs now.
#[derive(Debug, Clone)]
pub(super) struct Live {
    pub run: String,
    pub task: String,
    pub role: Role,
    pub started: DateTime<Utc>,
    pub coder: bool,
}

/// What the gate keeps between calls. Memory only: a restart starts no worker, so nothing here has to survive one.
#[derive(Default)]
pub(super) struct GateState {
    /// Worker session -> what it is.
    pub live: Mutex<HashMap<String, Live>>,
    /// (run, task) -> requests sent and not answered yet.
    pub flying: Mutex<HashMap<(String, String), u64>>,
    /// Worker session -> the hold the engine made (a refused request, a coder it stopped), read once when the worker ends.
    pub hits: Mutex<HashMap<String, Hold>>,
    /// Coder session -> what its stream counted so far.
    pub streamed: Mutex<HashMap<String, Streamed>>,
    /// (run, task) -> the progress of the task's worker (section 17.7), when the definition has a stall limit.
    pub stall: Mutex<HashMap<(String, String), super::stall::Watch>>,
}

/// Takes a worker out of `live` when its turn in `run_worker` is over, whatever way it ends.
pub(super) struct LiveGuard {
    engine: Arc<Engine>,
    pub slot: Arc<Mutex<Option<String>>>,
}

impl LiveGuard {
    pub fn new(engine: &Arc<Engine>) -> Self {
        Self { engine: engine.clone(), slot: Arc::new(Mutex::new(None)) }
    }
}

impl Drop for LiveGuard {
    fn drop(&mut self) {
        if let Some(session) = self.slot.lock().unwrap().take() {
            self.engine.stall_end(&session);
            self.engine.gate.live.lock().unwrap().remove(&session);
            self.engine.gate.streamed.lock().unwrap().remove(&session);
        }
    }
}

impl Engine {
    /// Connect the engine to the agent: the gate before each request and the taps (called once, by `Engine::new`).
    pub(super) fn install_gate(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        self.agent.set_request_gate(Arc::new({
            let weak = weak.clone();
            move |session| match weak.upgrade() {
                Some(engine) => engine.gate_request(session),
                None => Ok(Permit::none()),
            }
        }));
        self.agent.set_nobody_there(Arc::new({
            let weak = weak.clone();
            move |session| weak.upgrade().is_some_and(|engine| engine.works_unattended(session))
        }));
        self.agent.set_stream_tap(Arc::new({
            let weak = weak.clone();
            move |session, streamed| {
                if let Some(engine) = weak.upgrade() {
                    engine.coder_stream(session, streamed);
                }
            }
        }));
        self.install_prompt_log();
        self.agent.set_call_tap(Arc::new(move |session, tool, hash, touched| {
            if let Some(engine) = weak.upgrade() {
                engine.call_made(session, tool, hash, touched);
            }
        }));
    }

    /// A worker session of `run`/`task` exists and is about to run: from here its requests are gated and its time is counted.
    pub(super) fn register_worker(&self, run: &str, task: &str, role: Role, session: &str, coder: bool, slot: &Mutex<Option<String>>) {
        self.workers.lock().unwrap().insert(session.to_string(), (run.to_string(), task.to_string()));
        self.words_to(run, session);
        self.gate.hits.lock().unwrap().remove(session);
        self.gate.streamed.lock().unwrap().remove(session);
        self.gate.live.lock().unwrap().insert(session.to_string(), Live { run: run.into(), task: task.into(), role, started: self.now(), coder });
        self.stall_start(run, task, session);
        *slot.lock().unwrap() = Some(session.to_string());
        // The driver's one timer is set from what runs: it looks again now that this worker does (a coder's minutes, 17.4).
        if let Ok(cell) = self.cell(run) {
            cell.wake.notify_one();
        }
    }

    /// Seconds the workers running now of `run` (of `task` when given) have run.
    pub(super) fn live_seconds(&self, run: &str, task: Option<&str>, now: DateTime<Utc>) -> u64 {
        self.gate.live.lock().unwrap().values().filter(|l| l.run == run && task.is_none_or(|t| l.task == t)).map(|l| (now - l.started).num_seconds().max(0) as u64).sum()
    }

    fn moment(&self, run: &str, task: &str, now: DateTime<Utc>, flying: (u64, u64)) -> Moment {
        Moment { live_task: self.live_seconds(run, Some(task), now), live_run: self.live_seconds(run, None, now), flying_task: flying.1, flying_run: flying.0 }
    }

    /// Asked before each model request of a session of the agent (workflows.md section 17.3). A session that is no worker's is let through.
    pub(super) fn gate_request(self: &Arc<Self>, session: &str) -> Result<Permit, String> {
        let Some((run_id, task, worker)) = self.owner_of(session) else { return Ok(Permit::none()) };
        let Some(role) = self.gate.live.lock().unwrap().get(&worker).map(|l| l.role) else { return Ok(Permit::none()) };
        // Check and reserve under one lock, so two tasks cannot both take the last request of the run.
        let mut flying = self.gate.flying.lock().unwrap();
        let Some(run) = self.get(&run_id) else { return Ok(Permit::none()) };
        let now = self.now();
        let key = (run_id.clone(), task.clone());
        let (fly_run, fly_task) = (flying.iter().filter(|((r, _), _)| *r == run_id).map(|(_, n)| *n).sum::<u64>(), flying.get(&key).copied().unwrap_or(0));
        let refused = budget::check(&run, &task, role, &self.moment(&run_id, &task, now, (fly_run, fly_task))).map(|r| r.hold()).or_else(|| self.stall_gate(&run, &task, &worker, now));
        if let Some(hold) = refused {
            let text = hold.reason();
            drop(flying);
            self.gate.hits.lock().unwrap().insert(worker, hold);
            return Err(text);
        }
        *flying.entry(key.clone()).or_insert(0) += 1;
        drop(flying);
        let weak = Arc::downgrade(self);
        Ok(Permit::new(move || {
            if let Some(engine) = weak.upgrade() {
                let mut flying = engine.gate.flying.lock().unwrap();
                if let Some(n) = flying.get_mut(&key) {
                    *n = n.saturating_sub(1);
                    if *n == 0 {
                        flying.remove(&key);
                    }
                }
            }
        }))
    }

    /// May a coder of `role` start? The same check as a request, without a reservation (a coder makes its own requests).
    pub(super) fn gate_start(&self, run: &Run, task: &str, role: Role) -> Option<Hold> {
        let now = self.now();
        budget::check(run, task, role, &self.moment(&run.id, task, now, (0, 0))).map(|r| r.hold())
    }

    /// Stop a worker that reached a limit (workflows.md section 17.4): the hold is kept for `run_worker`, what a coder's stream had counted is
    /// added to the usage (its own report will not come), and the worker is stopped through the existing stop path.
    pub(super) fn trip(self: &Arc<Self>, session: &str, hold: Hold) {
        if self.gate.hits.lock().unwrap().insert(session.to_string(), hold).is_some() {
            return;
        }
        // Not held across `count`: it looks at the streams too (budget_warn.rs).
        let streamed = self.gate.streamed.lock().unwrap().remove(session);
        if let Some(s) = streamed {
            self.count(session, Reported { model: None, requests: Some(s.requests), input_tokens: s.input_tokens, output_tokens: s.output_tokens, cost: None });
        }
        let Some((run_id, _, _)) = self.owner_of(session) else { return };
        let (this, session) = (self.clone(), session.to_string());
        tokio::spawn(async move {
            if let Some(run) = this.get(&run_id) {
                let _ = this.agent.cancel_child(&run.run_session, &session).await;
            }
        });
    }

    /// What a coder's stream has counted so far (section 17.4): checked after the fact, at each event.
    pub(super) fn coder_stream(self: &Arc<Self>, session: &str, streamed: Streamed) {
        let Some((run_id, task, worker)) = self.owner_of(session) else { return };
        let Some(live) = self.gate.live.lock().unwrap().get(&worker).cloned().filter(|l| l.coder) else { return };
        self.gate.streamed.lock().unwrap().insert(worker.clone(), streamed);
        // What the stream counted may have crossed 70 % or 90 % of a limit (section 17.12).
        self.warn_budgets(&run_id);
        let Some(run) = self.get(&run_id) else { return };
        let now = self.now();
        // A number that is out of range is not a reason to stop the tool: it counts as not reported (workflows.md section 14.3).
        let tokens = |n: Option<u64>| n.filter(|n| *n <= MAX_TOKENS).unwrap_or(0);
        let own = Used { requests: streamed.requests.min(super::usage::MAX_REQUESTS), tokens: tokens(streamed.input_tokens).saturating_add(tokens(streamed.output_tokens)), seconds: 0 };
        let (mine, all) = budget::used_of(&run, &task, self.live_seconds(&run_id, Some(&task), now), self.live_seconds(&run_id, None, now));
        let add = |u: Used| Used { requests: u.requests + own.requests, tokens: u.tokens + own.tokens, seconds: u.seconds };
        let found = [(Scope::Run, budget::run_limits(&run), add(all)), (Scope::Task, budget::task_limits(&run, &task, live.role), add(mine))]
            .into_iter()
            .find_map(|(scope, limits, used)| budget::first_reached(&limits, &used, 0).filter(|(u, _, _)| *u != budget::Unit::Minutes).map(|(unit, n, limit)| (scope, unit, n, limit)));
        if let Some((scope, unit, used, limit)) = found {
            self.trip(&worker, Hold { kind: HoldKind::Budget, scope, unit: unit.word().into(), used, limit, over: used.saturating_sub(limit) });
        }
    }

    /// The driver's look at the minutes of the coders of a run (section 17.4): one that reached its limit is stopped; the moment the next one
    /// would is returned (the driver's one timer wakes then). `None` when no coder runs with a minutes limit.
    pub(super) fn watch_due(self: &Arc<Self>, id: &str) -> Option<DateTime<Utc>> {
        [self.coder_minutes_due(id), self.stall_due(id)].into_iter().flatten().min()
    }

    fn coder_minutes_due(self: &Arc<Self>, id: &str) -> Option<DateTime<Utc>> {
        self.warn_budgets(id);
        let run = self.get(id)?;
        let now = self.now();
        let coders: Vec<(String, Live)> = self.gate.live.lock().unwrap().iter().filter(|(_, l)| l.run == id && l.coder).map(|(s, l)| (s.clone(), l.clone())).collect();
        let mut next: Option<DateTime<Utc>> = None;
        for (session, live) in coders {
            let (mine, all) = budget::used_of(&run, &live.task, self.live_seconds(id, Some(&live.task), now), self.live_seconds(id, None, now));
            let running = |task: Option<&str>| self.gate.live.lock().unwrap().values().filter(|l| l.run == id && l.coder && task.is_none_or(|t| l.task == t)).count() as u64;
            for (scope, limits, used, n) in [(Scope::Run, budget::run_limits(&run), all, running(None)), (Scope::Task, budget::task_limits(&run, &live.task, live.role), mine, running(Some(&live.task)))] {
                let Some(minutes) = limits.minutes else { continue };
                let cap = minutes.saturating_mul(60);
                if used.seconds >= cap {
                    self.trip(&session, Hold { kind: HoldKind::Budget, scope, unit: "minutes".into(), used: used.seconds / 60, limit: minutes, over: (used.seconds - cap) / 60 });
                    break;
                }
                // The workers of the holder that run together use its minutes together: the first moment it could be reached.
                let at = now + Duration::seconds(((cap - used.seconds) / n.max(1)).max(1) as i64);
                next = Some(next.map_or(at, |x| x.min(at)));
                // The driver also looks when 70 % and 90 % of the minutes would be reached (the notices of section 17.12).
                for level in super::budget_warn::LEVELS {
                    let mark = (cap * level as u64).div_ceil(100);
                    if mark > used.seconds {
                        let at = now + Duration::seconds(((mark - used.seconds) / n.max(1)).max(1) as i64);
                        next = Some(next.map_or(at, |x| x.min(at)));
                    }
                }
            }
        }
        next
    }
}
