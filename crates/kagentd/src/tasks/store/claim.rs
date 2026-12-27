//! One pass of the runner (automations.md sections 2 and 3): which tasks start now, how
//! a claimed task is marked, and how a due time that does not start a run is recorded.

use super::policy::{decide, Due, Last, Missed, Tick, Word, CATCH_UP_WINDOW};
use super::*;
use crate::tasks::schedule::Schedule;

impl TaskStore {
    /// One pass of the runner: the tasks to start now. Each is marked running and gets its next `nextRun`, computed from the slot it
    /// runs, never from when it ends. What a due time comes to is `decide` (automations.md section 10). At most `max_agent` agent tasks
    /// run at once; the others wait for a later pass.
    pub fn claim(&self, now: DateTime<Local>, max_agent: u32) -> Vec<Task> {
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
                claimed.extend(self.start(&mut inner, i, now, due, by));
                continue;
            }
            // The weekly health check waits for mains (footprint.md section 7.3): its slot moves 30 minutes on. "Run now" still runs it.
            if !own && task.builtin.as_deref() == Some(super::WEEKLY_HEALTH) && !kagent_core::power::allow(kagent_core::power::Consumer::WeeklyCheck) {
                inner.tasks[i].next_run = Some(now + chrono::Duration::minutes(30));
                changed = true;
                continue;
            }
            let running = own.then_some("the run before is still going");
            let last = last_of(task);
            let policy = task.policy;
            let limit = if matches!(task.schedule, Some(Schedule::Once { .. })) { ON_TIME_ONCE } else { ON_TIME };
            // A time that comes while the task's own run goes is an overlap, never missed. The self queue's slot runs late while its
            // weekend lasts (the PC was off or asleep; factory.md section 10.1): once, as the queue's own file makes sure.
            let weekend_late = task.builtin.as_deref() == Some(super::SELF_QUEUE) && due.is_some_and(|slot| same_weekend(slot, now));
            let on_time = if own || weekend_late { Duration::MAX } else { limit };

            if let Some(kept) = kept {
                if let Some(slot) = due {
                    advance(&mut inner.tasks[i], now, slot);
                    changed = true;
                }
                let due = Due { slot: kept, on_time, times: 1 };
                let ready = matches!(decide(now, &due, running, last.as_ref(), &policy, true), Tick::Start { .. });
                if ready && !own && (!agent || free > 0) {
                    free -= usize::from(agent);
                    inner.tasks[i].queued_slot = None;
                    claimed.extend(self.start(&mut inner, i, now, None, None));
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
                advance(&mut inner.tasks[i], now, slot);
                changed = true;
                continue;
            }
            let due = Due { slot, on_time, times: times(task, slot, now) };
            match decide(now, &due, running, last.as_ref(), &policy, false) {
                Tick::Start { .. } => {
                    if agent && free == 0 {
                        continue;
                    }
                    free -= usize::from(agent);
                    claimed.extend(self.start(&mut inner, i, now, Some(slot), None));
                }
                Tick::Skip(word, _) => {
                    if matches!(word, Word::Missed | Word::TooOld) {
                        missed.push(self.miss(&mut inner, i, slot));
                    }
                    advance(&mut inner.tasks[i], now, slot);
                    changed = true;
                }
                Tick::Queue(_) => {
                    inner.tasks[i].queued_slot = Some(slot);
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
    /// `by` the Paired device that asked for the run (none for the machine and the schedule).
    fn start(&self, inner: &mut Inner, i: usize, now: DateTime<Local>, slot: Option<DateTime<Local>>, by: Option<RemoteOrigin>) -> Option<Task> {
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
        inner.running.insert(claimed.id.clone(), Running { token, agent, by });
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
