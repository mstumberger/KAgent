//! One pass of the runner (automations.md sections 2 and 3): which tasks start now, how
//! a claimed task is marked, and how a due time that does not start a run is recorded.

use super::decisions;
use super::policy::{decide, Decision, Due, Last, Missed, Other, Tick, Word, CATCH_UP_WINDOW};
use super::*;
use crate::tasks::schedule::Schedule;

impl TaskStore {
    /// `claim_with` when nothing outside the store runs: the tasks to start now.
    pub fn claim(&self, now: DateTime<Local>, max_agent: u32) -> Vec<Task> {
        self.claim_with(now, max_agent, &HashMap::new())
    }

    /// One pass of the runner: the tasks to start now. Each is marked running and gets its next `nextRun`, computed from the slot it
    /// runs, never from when it ends. A due time that does not start a run is a decision (`decide`, automations.md section 10). At most
    /// `max_agent` agent tasks run at once; the others wait for a later pass. `others` is what runs outside the store (workflow runs).
    pub fn claim_with(&self, now: DateTime<Local>, max_agent: u32, others: &HashMap<String, Other>) -> Vec<Task> {
        let mut inner = self.inner.lock().unwrap();
        let busy = inner.running.values().filter(|r| r.agent).count();
        let mut free = (max_agent.max(1) as usize).saturating_sub(busy);
        let mut claimed = Vec::new();
        let mut missed = Vec::new();
        let mut changed = false;
        for i in 0..inner.tasks.len() {
            let task = &inner.tasks[i];
            let id = task.id.clone();
            let own = inner.running.contains_key(&id);
            let requested = !own && inner.requested.contains_key(&id);
            let due = task.next_run.filter(|_| task.enabled && !task.done).filter(|slot| *slot <= now);
            let kept = task.queued_slot.filter(|_| task.enabled);
            if !requested && due.is_none() && kept.is_none() {
                continue;
            }
            let agent = task.kind == "agent";
            // "Run now" was asked: the task runs, whatever its schedule and policy say, and nothing is recorded.
            if requested {
                if agent && free == 0 {
                    continue;
                }
                // What was due anyway is the schedule's run, whoever asked for it too.
                let by = inner.requested.remove(&id).flatten().filter(|_| due.is_none());
                free -= usize::from(agent);
                claimed.extend(self.start(&mut inner, i, now, due, None, by));
                continue;
            }
            // The weekly health check waits for mains (footprint.md section 7.3): its slot moves 30 minutes on. "Run now" still runs it.
            if !own && task.builtin.as_deref() == Some(super::WEEKLY_HEALTH) && !kagent_core::power::allow(kagent_core::power::Consumer::WeeklyCheck) {
                inner.tasks[i].next_run = Some(now + chrono::Duration::minutes(30));
                changed = true;
                continue;
            }
            let other = others.get(&id);
            let going = other.and_then(|o| o.going.as_ref());
            let running = if own { Some(format!("the run that started {} is still going", task.last_run.unwrap_or(now).format("%a %H:%M"))) } else { going.map(|g| g.1.clone()) };
            let run = going.map(|g| g.0.clone());
            let last = other.and_then(|o| o.last.clone()).or_else(|| last_of(task));
            let policy = task.policy;
            let limit = if matches!(task.schedule, Some(Schedule::Once { .. })) { ON_TIME_ONCE } else { ON_TIME };
            // A time that comes while the task's own run goes is an overlap, never missed. The self queue's slot runs late while its
            // weekend lasts (the PC was off or asleep; factory.md section 10.1): once, as the queue's own file makes sure.
            let weekend_late = task.builtin.as_deref() == Some(super::SELF_QUEUE) && due.is_some_and(|slot| same_weekend(slot, now));
            let on_time = if own || weekend_late { Duration::MAX } else { limit };

            if let Some(kept) = kept {
                if let Some(slot) = due {
                    let why = "one time is already waiting for the last run to end".to_string();
                    decisions::note(&mut inner.tasks[i], decisions::record(now, slot, Word::Overlap, why, run));
                    advance(&mut inner.tasks[i], now, slot);
                    changed = true;
                }
                let due = Due { slot: kept, on_time, times: 1 };
                let ready = matches!(decide(now, &due, running.as_deref(), last.as_ref(), &policy, true), Tick::Start { .. });
                if ready && !own && (!agent || free > 0) {
                    free -= usize::from(agent);
                    inner.tasks[i].queued_slot = None;
                    claimed.extend(self.start(&mut inner, i, now, None, Some(kept), None));
                }
                continue;
            }
            let Some(slot) = due else { continue };
            // A task without a policy keeps what it did: a time that comes while its own run goes waits for as long as it is on time
            // (and runs if the run ends by then). Later than that it is an overlap, also when the run ended just before this pass.
            if policy.is_default() && now - slot <= limit && own {
                continue;
            }
            if policy.is_default() && !own && !weekend_late && now - slot > limit && went_during(task, slot) {
                let why = "the run before it was still going at that time".to_string();
                decisions::note(&mut inner.tasks[i], decisions::record(now, slot, Word::Overlap, why, run));
                advance(&mut inner.tasks[i], now, slot);
                changed = true;
                continue;
            }
            let due = Due { slot, on_time, times: times(task, slot, now) };
            match decide(now, &due, running.as_deref(), last.as_ref(), &policy, false) {
                Tick::Start { caught_up } => {
                    if agent && free == 0 {
                        continue;
                    }
                    free -= usize::from(agent);
                    if caught_up > 0 {
                        let why = format!("one run for {caught_up} missed time{}", if caught_up == 1 { "" } else { "s" });
                        let decision = Decision { count: Some(caught_up), ..decisions::record(now, slot, Word::CaughtUp, why, None) };
                        decisions::note(&mut inner.tasks[i], decision);
                    }
                    claimed.extend(self.start(&mut inner, i, now, Some(slot), Some(slot), None));
                }
                // A workflow run of this schedule still goes: the engine's truth is the starter's, which skips it and records it.
                Tick::Skip(Word::Overlap, _) if !own && inner.tasks[i].kind == super::KIND_WORKFLOW => {
                    claimed.extend(self.start(&mut inner, i, now, Some(slot), Some(slot), None));
                }
                Tick::Skip(word, why) => {
                    if matches!(word, Word::Missed | Word::TooOld) {
                        missed.push(self.miss(&mut inner, i, slot));
                    }
                    decisions::note(&mut inner.tasks[i], decisions::record(now, slot, word, why, run));
                    advance(&mut inner.tasks[i], now, slot);
                    changed = true;
                }
                Tick::Queue(why) => {
                    inner.tasks[i].queued_slot = Some(slot);
                    decisions::note(&mut inner.tasks[i], decisions::record(now, slot, Word::Queued, format!("kept until the last run ends: {why}"), run));
                    advance(&mut inner.tasks[i], now, slot);
                    changed = true;
                }
                Tick::Wait => {}
            }
        }
        if !claimed.is_empty() || changed {
            self.save(&inner);
        }
        for (id, run) in missed {
            self.emit_run(&id, &run);
        }
        claimed
    }

    /// Claim a task: marked running, a run record opened, and the next `nextRun` set. `slot` is the due time of the schedule,
    /// `scheduled` the time the run is for (none for "run now"), `by` the Paired device that asked for it
    /// (none for the machine and the schedule).
    fn start(&self, inner: &mut Inner, i: usize, now: DateTime<Local>, slot: Option<DateTime<Local>>, scheduled: Option<DateTime<Local>>, by: Option<RemoteOrigin>) -> Option<Task> {
        let task = &mut inner.tasks[i];
        task.last_run = Some(now);
        task.last_status = Some(RunStatus::Running);
        Self::keep(task, TaskRun::running(now));
        match (&task.schedule, slot) {
            (Some(schedule), Some(slot)) if schedule.repeats() => {
                // From the slot that runs, so later runs do not drift; from now when it
                // is long past (a "run now").
                task.next_run = schedule.next_run(if now - slot > ON_TIME { now } else { slot });
            }
            (Some(_), Some(_)) => {
                task.next_run = None;
                task.done = true;
            }
            _ => {
                // "Run now" outside its schedule (a to-do, a paused task, a run before
                // the scheduled time): a slot still ahead is kept.
                match task.schedule.as_ref() {
                    Some(schedule) if schedule.repeats() => task.next_run = task.next_run.filter(|n| *n > now).or_else(|| schedule.next_run(now)),
                    Some(_) => task.next_run = task.next_run.filter(|n| *n > now),
                    None => {}
                }
                task.done = task.schedule.is_some() && task.next_run.is_none();
            }
        }
        let token = CancellationToken::new();
        let agent = task.kind == "agent";
        let claimed = task.clone();
        inner.running.insert(claimed.id.clone(), Running { token, agent, by, slot: scheduled });
        Some(claimed)
    }

    /// A scheduled run that is too late: recorded in the history, not replayed.
    fn miss(&self, inner: &mut Inner, i: usize, slot: DateTime<Local>) -> (String, TaskRun) {
        let task = &mut inner.tasks[i];
        let run = TaskRun { at: slot, status: RunStatus::Missed, duration_sec: None, session_id: None, result: None };
        Self::keep(task, run.clone());
        task.last_run = Some(slot);
        task.last_status = Some(RunStatus::Missed);
        task.last_result = Some("missed: the daemon was down or busy".into());
        tracing::warn!(task = %task.id, "the run scheduled for {} was missed; it is not replayed", slot.format("%a %d %b %H:%M"));
        (task.id.clone(), run)
    }
}

/// The due time `slot` is used up without a run.
fn advance(task: &mut Task, now: DateTime<Local>, slot: DateTime<Local>) {
    match task.schedule.as_ref() {
        Some(schedule) if schedule.repeats() => task.next_run = schedule.next_run(if now - slot > ON_TIME { now } else { slot }),
        _ => {
            task.next_run = None;
            task.done = true;
        }
    }
}

/// How many times of the schedule have passed from `slot` up to now, for a catch-up run; counted only inside its window.
fn times(task: &Task, slot: DateTime<Local>, now: DateTime<Local>) -> u32 {
    let mut n = 1;
    if task.policy.missed != Missed::CatchUpOne || now - slot > CATCH_UP_WINDOW {
        return n;
    }
    let Some(schedule) = task.schedule.as_ref().filter(|s| s.repeats()) else { return n };
    let mut at = slot;
    while let Some(next) = schedule.next_run(at).filter(|next| *next > at && *next <= now) {
        at = next;
        n += 1;
    }
    n
}

/// Whether the last run of the task was going at `slot`.
fn went_during(task: &Task, slot: DateTime<Local>) -> bool {
    last_of(task).is_some_and(|last| last.started <= slot && last.finished.is_some_and(|finished| finished >= slot))
}

/// The last run of a task, from its history.
fn last_of(task: &Task) -> Option<Last> {
    let run = task.runs.iter().rev().find(|r| !matches!(r.status, RunStatus::Missed | RunStatus::Running))?;
    let seconds = i64::try_from(run.duration_sec.unwrap_or(0)).unwrap_or(0);
    let failed = matches!(run.status, RunStatus::Failed | RunStatus::Timeout | RunStatus::Cancelled);
    Some(Last { started: run.at, finished: Some(run.at + Duration::seconds(seconds)), failed })
}

/// Whether `now` is in the weekend of `slot`: from the Saturday 00:00 of the slot's week to the Monday 00:00 after it, local time.
pub fn same_weekend(slot: DateTime<Local>, now: DateTime<Local>) -> bool {
    use chrono::Datelike;
    let saturday = |t: DateTime<Local>| match t.weekday() {
        chrono::Weekday::Sat => Some(t.date_naive()),
        chrono::Weekday::Sun => t.date_naive().pred_opt(),
        _ => None,
    };
    matches!((saturday(slot), saturday(now)), (Some(a), Some(b)) if a == b) && now >= slot
}
