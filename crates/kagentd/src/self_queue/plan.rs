//! The weekend and "work on your todo" (factory.md sections 10.1 to 10.5): the week's session review, then the accepted `self` tickets
//! planned through the desk one at a time under its cap and the reserve, then ONE outcome. Nothing here can build: there is no call of
//! `Desk::go` in this module, and the desk refuses `Caller::Schedule` anyway.

use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration as Days, Local, NaiveDate, Utc};

use super::{store::Limit, SelfQueue, OFF};
use crate::tickets::desk::{Phase, Trigger};
use crate::tickets::outcome::{Event, Outcome, SELF_KEY};
use crate::tickets::{Kind, State, Ticket};

/// A limit that gave no reset time holds this long.
const LIMIT_HOURS: i64 = 5;

/// What a run of the queue came to.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Summary {
    pub planned: Vec<String>,
    /// Of the planned, those marked `security`.
    pub security: Vec<String>,
    pub failed: Vec<String>,
    /// Not planned, with the reason written on the ticket.
    pub waited: Vec<(String, String)>,
}

/// The Saturday of the weekend `t` is in, if it is.
pub fn saturday_of(t: DateTime<Local>) -> Option<NaiveDate> {
    match t.weekday() {
        chrono::Weekday::Sat => Some(t.date_naive()),
        chrono::Weekday::Sun => t.date_naive().pred_opt(),
        _ => None,
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl SelfQueue {
    /// The weekend's run (factory.md 10.1, 10.2): refused when off; once per weekend; the week's review, the plans, one outcome.
    pub async fn weekend_at(&self, now: DateTime<Local>) -> Result<String, String> {
        let cfg = self.config();
        if !cfg.enabled {
            return Err(OFF.into());
        }
        let _flag = self.take()?;
        let weekend = saturday_of(now);
        let mut state = self.files.state();
        if let Some(sat) = weekend {
            if state.last_weekend == Some(sat) {
                return Err(format!("this weekend ran already ({sat})"));
            }
            // Written before any work: a restart in the middle, a late start or a second slot runs nothing more.
            state.last_weekend = Some(sat);
            self.files.save_state(&state)?;
        }
        let today = now.date_naive();
        let ids = self.review.sessions_between(today - Days::days(6), today).await;
        let review = match self.review.review_sessions(ids, u32::MAX, false).await {
            Ok(r) => Ok((r.sessions.iter().filter(|s| matches!(s.outcome, crate::review::store::Outcome::Reviewed | crate::review::store::Outcome::Signals | crate::review::store::Outcome::Clean)).count(), r.sessions.iter().map(|s| s.findings).sum::<usize>())),
            Err(e) => Err(e.message().to_string()),
        };
        let summary = self.plan_all(cfg.plans_per_weekend as usize).await;
        let id = match weekend {
            Some(sat) => format!("self:{sat}"),
            None => format!("self:now:{}", now.format("%Y-%m-%dT%H:%M")),
        };
        self.tell(id, &summary, Some(&review));
        let line = Self::line(&summary, Some(&review));
        state.last_result = line.clone();
        state.last_at = Some(Utc::now());
        if let Err(e) = self.files.save_state(&state) {
            tracing::warn!("the self queue's state was not written: {e}");
        }
        Ok(line)
    }

    /// "Work on your todo" (factory.md 10.5): the ready self tickets planned at once, in the daemon; the keys it will plan.
    pub fn plan_now(&self) -> Result<Vec<String>, String> {
        let flag = self.take()?;
        std::mem::forget(flag);
        let keys: Vec<String> = self.candidates().into_iter().take(self.config().plans_per_weekend as usize).map(|t| t.key).collect();
        let Some(me) = self.me() else {
            self.running.store(false, std::sync::atomic::Ordering::SeqCst);
            return Err("the self queue is shutting down".into());
        };
        let at = (self.now)();
        tokio::spawn(async move {
            let _flag = super::Running(&me.running);
            let summary = me.plan_all(me.config().plans_per_weekend as usize).await;
            me.tell(format!("self:now:{}", at.format("%Y-%m-%dT%H:%M:%S")), &summary, None);
        });
        Ok(keys)
    }

    /// The accepted `self` tickets (factory.md 10.2): ready, in backlog or todo, not planned (or the last plan failed), oldest first.
    pub fn candidates(&self) -> Vec<Ticket> {
        let mut all: Vec<Ticket> = self
            .tickets
            .list(&Default::default())
            .tickets
            .into_iter()
            .filter(|t| t.kind == Some(Kind::SelfWork) && t.ready && matches!(t.state, State::Backlog | State::Todo))
            .filter(|t| matches!(self.desk.entry(&t.key).phase, Phase::Waiting | Phase::Failed))
            .collect();
        all.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.key.cmp(&b.key)));
        all
    }

    /// Plan the candidates one at a time, at most `max`; the rest and those the reserve holds get the reason on the ticket.
    pub async fn plan_all(&self, max: usize) -> Summary {
        let mut out = Summary::default();
        let mut stopped: Option<String> = None;
        for (i, t) in self.candidates().into_iter().enumerate() {
            let why = if i >= max {
                Some(format!("Waits: the self queue plans at most {max} tickets in one run (selfQueue.plansPerWeekend): it is planned next weekend, or by your click."))
            } else {
                stopped.clone().or_else(|| self.held(Utc::now()))
            };
            if let Some(why) = why {
                if stopped.is_none() && i < max {
                    stopped = Some(why.clone());
                }
                let _ = self.desk.hold(&t.key, why.clone()).await;
                out.waited.push((t.key.clone(), why));
                continue;
            }
            if let Err(e) = self.desk.start(&t.key, Trigger::Schedule, None).await {
                // The desk wrote its reason on the ticket (its cap, a rule, a start that failed).
                out.waited.push((t.key.clone(), e.message().to_string()));
                continue;
            }
            let e = self.wait_plan(&t.key).await;
            match e.phase {
                Phase::Planned => {
                    out.planned.push(t.key.clone());
                    if e.security || self.tickets.get(&t.key).is_ok_and(|t| t.labels.iter().any(|l| l == crate::tickets::desk::brief::SECURITY_LABEL)) {
                        out.security.push(t.key.clone());
                    }
                }
                Phase::Planning => out.waited.push((t.key.clone(), "its plan run is still going".into())),
                _ => {
                    out.failed.push(t.key.clone());
                    if e.reason.contains("usage limit") {
                        self.limit_seen(&e.reason, Utc::now());
                        stopped = self.held(Utc::now());
                    }
                }
            }
        }
        out
    }

    /// The desk's state of `key` once its plan run ended (or the limit of one plan passed).
    async fn wait_plan(&self, key: &str) -> crate::tickets::desk::Entry {
        let end = tokio::time::Instant::now() + self.plan_limit;
        loop {
            let e = self.desk.entry(key);
            if e.phase != Phase::Planning || tokio::time::Instant::now() >= end {
                return e;
            }
            tokio::time::sleep(self.poll()).await;
        }
    }

    /// A Claude Code limit was seen (factory.md 10.4): kept until its reset, or for five hours.
    pub fn limit_seen(&self, said: &str, now: DateTime<Utc>) {
        let until = kagent_core::workflow::limit::reset_time(said, now).filter(|t| *t > now).unwrap_or(now + Days::hours(LIMIT_HOURS));
        let said = crate::tickets::outcome::make::clean(said, 200);
        if let Err(e) = self.files.save_limit(&Limit { until, said }) {
            tracing::warn!("the self queue's limit was not written: {e}");
        }
    }

    /// Why no plan run may start now (the reserve of factory.md 10.4), or `None`.
    pub fn held(&self, now: DateTime<Utc>) -> Option<String> {
        let local = |t: DateTime<Utc>| t.with_timezone(&Local).format("%H:%M").to_string();
        if let Some(l) = self.files.limit().filter(|l| l.until > now) {
            return Some(format!("Waits: Claude Code's usage limit was reached ({}); it is kept for you until {}.", l.said, local(l.until)));
        }
        let engine = self.engine.get()?;
        let parked = engine.list(None).into_iter().filter(|r| r.state == kagent_core::workflow::RunState::Parked).min_by_key(|r| r.parked_until)?;
        Some(match parked.parked_until {
            Some(t) => format!("Waits: run {} is parked for a usage limit; the rest is kept for you until {}.", parked.id, local(t)),
            None => format!("Waits: run {} is parked for a usage limit; the rest is kept for you until it goes on.", parked.id),
        })
    }

    /// The one line of the task's run.
    pub fn line(s: &Summary, review: Option<&Result<(usize, usize), String>>) -> String {
        let reviewed = match review {
            Some(Ok((n, f))) => format!("reviewed {} ({}); ", plural(*n, "session", "sessions"), plural(*f, "finding", "findings")),
            Some(Err(e)) => format!("no review ({e}); "),
            None => String::new(),
        };
        let total = s.planned.len() + s.failed.len() + s.waited.len();
        format!("{reviewed}planned {} of {} self tickets ({} security); nothing was built", s.planned.len(), total, s.security.len())
    }

    /// The ONE outcome (factory.md 10.3): none when there was nothing to plan and nothing waited.
    pub(crate) fn tell(&self, id: String, s: &Summary, review: Option<&Result<(usize, usize), String>>) {
        if s.planned.is_empty() && s.failed.is_empty() && s.waited.is_empty() {
            return;
        }
        let Some(outcomes) = self.outcomes.get() else { return };
        let done = match s.planned.len() {
            0 => "No self-improvement plan was made.".to_string(),
            1 => format!("1 self-improvement plan is ready for your review: {}.", s.planned[0]),
            n => format!("{n} self-improvement plans are ready for your review: {}.", s.planned.join(", ")),
        };
        let verified = match review {
            Some(Ok((n, f))) => format!("Nothing was built; the session review read {} and proposed {}.", plural(*n, "session", "sessions"), plural(*f, "finding", "findings")),
            Some(Err(e)) => format!("Nothing was built; the session review did not run: {}.", e.trim_end_matches('.')),
            None => "Nothing was built.".to_string(),
        };
        let mut open = if s.planned.is_empty() { "Nothing waits for your go.".to_string() } else { "Each plan is on its ticket: Go, Ask for changes or Drop.".to_string() };
        match s.security.len() {
            0 => {}
            1 => open.push_str(" 1 of them touches the safety of the system and needs your click."),
            n => open.push_str(&format!(" {n} of them touch the safety of the system and need your click.")),
        }
        if let Some((_, why)) = s.waited.first() {
            open.push_str(&format!(" {} more {}: {}", s.waited.len(), if s.waited.len() == 1 { "waits" } else { "wait" }, why.trim_start_matches("Waits: ")));
        } else if !s.failed.is_empty() {
            open.push_str(&format!(" {} brought no plan: plan again on the ticket.", plural(s.failed.len(), "ticket", "tickets")));
        }
        let project = self.tickets.get(s.planned.first().or(s.failed.first()).or(s.waited.first().map(|w| &w.0)).map(String::as_str).unwrap_or_default()).ok().and_then(|t| t.project);
        let o = Outcome { id, key: SELF_KEY.into(), event: Event::SelfPlans, kind: Some(Kind::SelfWork), project, ruled: false, sentences: [done, verified, open], plan_hash: None, security: !s.security.is_empty(), run: None, at: Utc::now(), told: false, toasted: false };
        outcomes.record(o);
    }
}

/// The queue's view for the card (factory.md 10.9).
pub fn view(q: &Arc<SelfQueue>, next_run: Option<DateTime<Local>>) -> serde_json::Value {
    let cfg = q.config();
    let state = q.files.state();
    let today = (q.now)().date_naive();
    serde_json::json!({
        "enabled": cfg.enabled, "day": cfg.day.word(), "at": cfg.at, "plansPerWeekend": cfg.plans_per_weekend, "buildsPerDay": cfg.builds_per_day,
        "nextRun": next_run, "lastWeekend": state.last_weekend, "lastResult": state.last_result,
        "buildsToday": q.files.builds(today), "building": q.building().map(|(key, run)| serde_json::json!({"key": key, "run": run})),
        "held": q.held(Utc::now()), "running": q.is_running(),
    })
}
