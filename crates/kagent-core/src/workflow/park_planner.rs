//! A planner that ends on a usage limit parks the run (workflows.md section 13.13): the run is `parked` with a `PlannerPark`, one
//! timer wakes it after the reset (the same clock and rules as a parked task), and the planner starts again with its first prompt.

use chrono::{DateTime, Duration, Utc};
use tokio_util::sync::CancellationToken;

use super::engine::Engine;
use super::limit::LimitHit;
use super::model::{PlannerPark, Run, RunState};
use super::park::{when, LATE_MINUTES, MAX_PARKS, NO_RESET_LINE, WAKE_AFTER_SECS};

impl Engine {
    /// The planner of `id` ended on `hit`: park the run (a wake time when the reset is known), or fail it (too many parks).
    /// `false` when the run was stopped meanwhile.
    pub(super) fn park_planner(&self, id: &str, cancel: &CancellationToken, hit: &LimitHit) -> bool {
        let (now, auto) = (self.now(), self.config().continue_after_limit);
        let outcome = self.modify_if(id, Some(cancel), |run| {
            if run.state != RunState::Planning {
                return None;
            }
            if run.planner_parks >= MAX_PARKS {
                return Some(false);
            }
            run.planner_parks += 1;
            run.planner_park = Some(PlannerPark { reason: hit.said.clone(), until: hit.until, since: now, auto });
            run.state = RunState::Parked;
            run.reason = match hit.until {
                Some(t) => format!("a usage limit: continues at {}", when(t, now)),
                None => "a usage limit: no reset time known; press Continue".into(),
            };
            Some(true)
        });
        match outcome {
            Ok(Some(Some(true))) => {
                let text = match hit.until {
                    Some(u) => format!("the planner is parked until {}: {}", when(u, now), hit.said),
                    None => format!("the planner is {NO_RESET_LINE}: {}", hit.said),
                };
                self.parked_notice(id, "warn", &text);
                true
            }
            Ok(Some(Some(false))) => {
                self.end_run(id, RunState::Failed, &format!("the planner ran into a usage limit again after {MAX_PARKS} parks: {}", hit.said), cancel);
                false
            }
            _ => false,
        }
    }

    /// When a parked planner wakes by itself: `Some(Ok(()))` now, `Some(Err(at))` at `at`, `None` never (Continue only).
    pub(super) fn planner_wake(run: &Run, now: DateTime<Utc>, auto: bool) -> Option<Result<(), DateTime<Utc>>> {
        if !auto {
            return None;
        }
        let until = run.planner_park.as_ref().and_then(|p| p.until)?;
        if now > until + Duration::minutes(LATE_MINUTES) {
            return None;
        }
        let at = until + Duration::seconds(WAKE_AFTER_SECS);
        Some(if at <= now { Ok(()) } else { Err(at) })
    }

    /// The planner plans again: the run is `planning`, the park is cleared. `false` when the run is not parked for its planner.
    pub(super) fn resume_planner(&self, id: &str, cancel: Option<&CancellationToken>, why: &str) -> bool {
        let done = self
            .modify_if(id, cancel, |run| {
                if run.state != RunState::Parked || run.planner_park.is_none() {
                    return false;
                }
                run.planner_park = None;
                run.state = RunState::Planning;
                run.reason = String::new();
                true
            })
            .ok()
            .flatten()
            .unwrap_or(false);
        if done {
            self.parked_notice(id, "info", &format!("the planner goes on: {why}"));
        }
        done
    }

    /// The driver of a run parked for its planner: wait for the reset, Continue or a stop. `true`: the run plans again.
    pub(super) async fn planner_wait(&self, id: &str, cancel: &CancellationToken) -> bool {
        let Ok(cell) = self.cell(id) else { return false };
        loop {
            if cancel.is_cancelled() {
                return false;
            }
            let run = cell.run.lock().unwrap().clone();
            if run.state != RunState::Parked || run.planner_park.is_none() {
                return run.state == RunState::Planning;
            }
            let delay = match Self::planner_wake(&run, self.now(), self.config().continue_after_limit) {
                Some(Ok(())) => return self.resume_planner(id, Some(cancel), "the limit has reset"),
                Some(Err(at)) => Some((at - self.now()).to_std().unwrap_or_default().min(self.config().park_chunk)),
                None => None,
            };
            tokio::select! {
                _ = cell.wake.notified() => {}
                _ = cancel.cancelled() => return false,
                _ = async { match delay { Some(d) => tokio::time::sleep(d).await, None => std::future::pending::<()>().await } } => {}
            }
        }
    }
}
