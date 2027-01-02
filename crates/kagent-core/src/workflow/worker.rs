//! A worker's turn (workflows.md section 3): start a subagent for a role, or continue one that ended, wait for it, and say
//! how it ended. The run's cancellation ends it.

use std::sync::Arc;

use chrono::Utc;
use tokio_util::sync::CancellationToken;

use super::definition::{Kind, Role, WorkerRef};
use super::engine::Engine;
use super::model::WorkerRecord;
use crate::agent::children::{cut, ChildRequest, ChildStatus, MAX_DESCRIPTION_CHARS};

/// Why a worker gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Stop {
    /// The run was stopped or paused: nothing is recorded.
    Interrupted,
    Failed(String),
    /// A subagent failed in a way that is worth one new attempt (workflows.md section 15.2): the reason, in words of the engine.
    Transient(String),
    /// The worker ended on a usage limit (workflows.md section 13.1): the task parks, or fails when no reset is known.
    Limited(super::limit::LimitHit),
    /// A request was refused or a worker was stopped at a budget or a stall limit (workflows.md section 17): the task waits for the owner.
    Budget(super::budget::Hold),
}

pub(super) struct Outcome {
    pub session: String,
    pub text: String,
    /// Files its calls changed.
    pub changed: Vec<String>,
}

/// What to say to the worker: a new one gets `fresh`; with `resume` (a session of a worker that ended, and the text to go on
/// with) the same session goes on, and when that is not possible a new one starts with `fresh`.
pub(super) struct Prompt {
    pub fresh: String,
    pub resume: Option<(String, String)>,
    /// The text of the skill of a flow's node (flows.md section 3.6): part of a subagent's system prompt, the head of a coding agent's brief.
    pub skill: Option<String>,
}

impl Engine {
    /// Run one worker of `run` for `role` (of `task`, empty for the planner) and wait for its answer.
    pub(super) async fn run_worker(self: &Arc<Self>, run_id: &str, task: &str, role: Role, what: &str, prompt: Prompt, round: u32, cancel: &CancellationToken) -> Result<Outcome, Stop> {
        let run = self.get(run_id).ok_or_else(|| Stop::Failed("the run is gone".into()))?;
        let step = run.definition.step(role).ok_or_else(|| Stop::Failed(format!("the workflow has no {} step", role.word())))?;
        // The implementer's worker is the task's member of a team, else the one its class picks (workflows.md sections 26.4, 19.3);
        // every other role has one worker.
        // The reviewer of a team's round is the member the engine chose for it, with its review worker (workflows.md section 26.4).
        let (worker, step_model): (Option<WorkerRef>, Option<String>) = match role {
            _ if super::team_run::team_role(&run, role) => {
                let member = run.task(task).and_then(|t| super::team_run::review_member(&run, t)).ok_or_else(|| Stop::Failed("no member was chosen to review this round".into()))?;
                let (w, m) = self.review_worker(member).map_err(|why| Stop::Failed(format!("{} cannot review now: {why}", member.name)))?;
                (Some(w), m)
            }
            Role::Implementer => run.task(task).and_then(|t| run.definition.worker_for(t)).map_or((None, None), |(w, m)| (Some(w.clone()), m.map(str::to_string))),
            _ => (step.worker.clone(), step.model.clone()),
        };
        let worker = worker.ok_or_else(|| Stop::Failed(format!("the {} step has no worker", role.word())))?;
        let worker = &worker;
        let coder = worker.kind == Kind::Coder;
        // A limit that is reached already: a coder is not started (a subagent is refused at its first request, 17.3).
        if coder {
            if let Some(hold) = self.gate_start(&run, task, role) {
                return Err(Stop::Budget(hold));
            }
        }
        let mut profile = if coder { None } else { Some(self.profile_for_run(&run, &worker.profile).ok_or_else(|| Stop::Failed(format!("the profile '{}' no longer exists: a worker never runs with a recorded copy of one that is gone", worker.profile)))?) };
        // A planner and a reviewer cannot change anything, whatever their profile says (workflows.md section 3.1).
        if matches!(role, Role::Planner | Role::Reviewer) {
            if let Some(p) = profile.as_mut() {
                p.read_only = true;
            }
        }
        let mut prompt = prompt;
        if let Some(skill) = prompt.skill.take() {
            match profile.as_mut() {
                Some(p) => p.prompt = format!("{}\n\n{skill}", p.prompt.trim_end()),
                None => prompt.fresh = format!("{skill}\n\n---\n\n{}", prompt.fresh),
            }
        }
        // The model the owner picked for this role of the task wins over the step's (workflows.md section 17.6).
        let model = run.task(task).and_then(|t| t.models.get(role.word()).cloned()).or(step_model);
        // A task with its own worktree works there, reviewer included (workflows.md section 13.6).
        let folder = run.task(task).and_then(|t| t.worktree.as_ref()).map(|w| w.path.clone());
        if cancel.is_cancelled() {
            return Err(Stop::Interrupted);
        }
        let description = cut(what, MAX_DESCRIPTION_CHARS).to_string();
        let mut resumed = None;
        // The worker's box (workflows.md section 29): its commands in the project's sandbox, its file tools confined.
        let wbox = self.worker_box(&run, task);
        // The guard takes the worker out of the engine's list of running workers however this function ends.
        let live = super::gate::LiveGuard::new(self);
        // A coding agent cannot go on with a second message (coders.md section 12): a new run with the first one's text.
        if let Some((session, text)) = prompt.resume.as_ref().filter(|_| !coder) {
            self.register_worker(run_id, task, role, session, false, &live.slot);
            self.agent.set_worker_box(session, Some(wbox.clone()));
            if self.agent.resume_child(&run.run_session, session, text).await.is_ok() {
                resumed = Some(session.clone());
            } else {
                self.gate.live.lock().unwrap().remove(session);
                *live.slot.lock().unwrap() = None;
            }
        }
        // The worker is registered before its first turn can ask for a request, so the budget is checked from the first one.
        let created = {
            let (this, run_id, task, slot, wbox) = (self.clone(), run_id.to_string(), task.to_string(), live.slot.clone(), wbox.clone());
            Box::new(move |id: &str| {
                this.register_worker(&run_id, &task, role, id, coder, &slot);
                // Before its first call, or before a coder's process starts: the box.
                this.agent.set_worker_box(id, Some(wbox));
                // Before its first call: the task's write-set (workflows.md section 25.6).
                this.guard_worker(&run_id, &task, role, id);
            }) as Box<dyn FnOnce(&str) + Send>
        };
        // The session of a run holds the reports of its workers, as plain words: a step of a flow gets what its prompt names, in a fence, and
        // nothing else (flows.md section 2.4).
        let no_digest = run.flow.is_some() || (run.compare.is_some() && role == Role::Reviewer);
        let session = match (resumed, profile) {
            (Some(s), _) => s,
            (None, None) => self.start_coder_worker(role, worker, model, &run, no_digest, folder.as_deref().unwrap_or(&run.project), description, prompt.fresh.clone(), created).await?,
            (None, Some(profile)) => {
                let req = ChildRequest { parent: run.run_session.clone(), description, prompt: prompt.fresh.clone(), profile, model, worker: true, no_digest, strong: None };
                match self.agent.start_child_in(req, folder.clone(), Some(created)).await {
                    Ok(view) => view.id,
                    Err(e) => return Err(Stop::Failed(format!("the {} could not start: {e:#}", role.word()))),
                }
            }
        };
        self.workers.lock().unwrap().insert(session.clone(), (run_id.to_string(), task.to_string()));
        // A worker that goes on in its session (after a restart too) keeps the write-set of its task.
        if !coder {
            self.guard_worker(run_id, task, role, &session);
            self.agent.set_worker_box(&session, Some(wbox));
        }
        let attempt = run.task(task).and_then(|t| t.attempts.last()).map_or(0, |a| a.n);
        let record_start = Utc::now();
        let record = WorkerRecord { role: role.word().into(), session: session.clone(), round, started_at: record_start, ended_at: None, usage: Default::default(), attempt, model: None, replaced: None };
        let known = self
            .modify_if(run_id, Some(cancel), |r| {
                if role == Role::Planner {
                    r.planner_session = Some(session.clone());
                } else if let Some(t) = r.task_mut(task) {
                    if !t.workers.iter().any(|w| w.session == session) {
                        t.workers.push(record);
                    }
                }
            })
            .map_err(|e| Stop::Failed(e.to_string()))?;
        if known.is_none() {
            let _ = self.agent.cancel_child(&run.run_session, &session).await;
            return Err(Stop::Interrupted);
        }
        // Messages that waited for this worker go in now (a coding agent takes none: they expire).
        if !coder {
            self.flush_messages(run_id, task);
        }
        let Some((_, _, mut rx)) = self.agent.child_of(&run.run_session, &session) else { return Err(Stop::Failed("the worker is gone".into())) };
        let end = tokio::select! {
            r = wait_end(&mut rx) => match r {
                Some(end) => end,
                None => return Err(Stop::Failed("the worker is gone".into())),
            },
            _ = cancel.cancelled() => {
                self.gate.hits.lock().unwrap().remove(&session);
                let _ = self.agent.cancel_child(&run.run_session, &session).await;
                // The time it ran counts too: from its start, as it has no end to read.
                self.count_seconds(run_id, task, &session, (Utc::now() - record_start).num_seconds().max(0) as u64);
                return Err(Stop::Interrupted);
            }
        };
        let changed: Vec<String> = self.agent.child_of(&run.run_session, &session).map(|(v, _, _)| v.files.into_iter().filter(|f| f.changed).map(|f| f.path).collect()).unwrap_or_default();
        let _ = self.modify_if(run_id, Some(cancel), |r| {
            if let Some(w) = r.task_mut(task).and_then(|t| t.workers.iter_mut().find(|w| w.session == session)) {
                w.ended_at = Some(Utc::now());
                // A KAgent worker's detail is the line of the files it replaced; a coder's is its own report line.
                w.replaced = (!coder).then(|| end.detail.trim().to_string()).filter(|d| !d.is_empty());
            }
        });
        self.count_seconds(run_id, task, &session, end.seconds);
        // A request the gate refused, or a worker the engine stopped, at a budget or a stall (workflows.md section 17): not the owner's stop.
        let held = self.gate.hits.lock().unwrap().remove(&session).filter(|_| !cancel.is_cancelled());
        let limit = if end.status == ChildStatus::Failed && held.is_none() { self.limit_of(&session, coder, &end) } else { None };
        if let Some(hold) = held {
            return Err(Stop::Budget(hold));
        }
        match end.status {
            ChildStatus::Done if end.output.trim().is_empty() => Err(Stop::Failed(format!("the {} gave no answer", role.word()))),
            ChildStatus::Done => Ok(Outcome { session, text: end.output, changed }),
            ChildStatus::Failed if limit.is_some() => Err(Stop::Limited(limit.expect("checked"))),
            // A subagent that could not reach its provider, or whose request ran out of time (never a coder: its words are data, 15.2).
            ChildStatus::Failed if !coder && end.error.as_deref().is_some_and(|e| super::attempts::transient_reason(e).is_some()) => Err(Stop::Transient(super::attempts::clean(end.error.as_deref().unwrap_or_default()))),
            ChildStatus::Failed => Err(Stop::Failed(end.error.filter(|e| !e.is_empty()).or_else(|| Some(cut(end.output.trim(), 300).to_string()).filter(|o| !o.is_empty())).unwrap_or_else(|| "the worker failed".into()))),
            _ if cancel.is_cancelled() => Err(Stop::Interrupted),
            _ => Err(Stop::Failed(format!("the {} was stopped before it answered", role.word()))),
        }
    }
}

impl Engine {
    /// Whether a failed worker ended on a usage limit: a coder says so in its error, a subagent through the route book (which gives
    /// its note once, so this is called once per end).
    fn limit_of(&self, session: &str, coder: bool, end: &crate::agent::children::End) -> Option<super::limit::LimitHit> {
        if coder { end.error.as_deref().and_then(|e| super::limit::from_coder_error(e, self.now())) } else { super::limit::from_subagent(end, self.agent.limit_seen(session)) }
    }
}

/// Wait until the child has ended. A function of its own: the guard of `wait_for` must not live in the caller's future.
async fn wait_end(rx: &mut tokio::sync::watch::Receiver<Option<crate::agent::children::End>>) -> Option<crate::agent::children::End> {
    loop {
        if let Some(end) = rx.borrow_and_update().clone() {
            return Some(end);
        }
        rx.changed().await.ok()?;
    }
}
