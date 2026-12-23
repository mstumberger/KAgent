//! The loop and one poll (pr-readiness.md sections 4 and 7). `tick` is one step with the clock of the deps, so a test drives it with a
//! fake clock; `run_loop` only waits for the time, a wake-up or a change of settings (no timer runs when there is nothing to do).

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use kagent_core::protocol::AgentEvent;
use serde_json::Value;

use super::gh::{Failed, Failure, GhCall, GhOut};
use super::poll::{self, ERRORS_PAUSE, LOW_REMAINING, NOT_FOUND_END};
use super::reading::{self, CheckRow, PrState, Threads};
use super::store::{code, Watch, WatchState};
use super::verdict::{verdict, Verdict};
use super::{notice, Inner, Readiness};

/// The notices and audit lines of a step, sent after the lock is let go.
#[derive(Default)]
struct Out {
    events: Vec<AgentEvent>,
    audits: Vec<Value>,
}

impl Out {
    fn flush(self, r: &Readiness) {
        self.audits.into_iter().for_each(|a| r.audit(a));
        self.events.into_iter().for_each(|e| r.tell(e));
    }
}

fn end(w: &mut Watch, why: &str, out: &mut Out) {
    w.state = WatchState::Ended { code: why.into() };
    out.audits.push(notice::audit_data(w, "ended", why));
    out.events.extend(notice::end_notice(w, why));
}

/// After the clock was set back: a `next_at` later than the longest backoff is due one interval from now, a pause later than the longest
/// pause ends at most that long from now, a reading "in the future" was read now, and a call time later than now counts as now.
/// Says whether a watch changed.
fn clamp(g: &mut Inner, now: DateTime<Utc>) -> bool {
    let mut changed = false;
    for w in g.file.watches.iter_mut().filter(|w| w.state.active()) {
        if w.next_at > now + Duration::seconds(poll::BACKOFF_MAX_SECS) {
            w.next_at = now + Duration::seconds(poll::MIN_INTERVAL_SECS);
            changed = true;
        }
        if w.checked_at.is_some_and(|t| t > now) {
            w.checked_at = Some(now);
            changed = true;
        }
        if let WatchState::Paused { until: Some(u), .. } = &mut w.state {
            if *u > now + Duration::seconds(poll::LIMIT_MAX_SECS) {
                *u = now + Duration::seconds(poll::LIMIT_MAX_SECS);
                changed = true;
            }
        }
    }
    g.pace.clamp(now);
    changed
}

fn is_global(f: &Failed) -> bool {
    matches!(f.failure, Failure::NotLoggedIn | Failure::GhMissing | Failure::RateLimited)
}

impl Readiness {
    pub(super) async fn run_loop(self: Arc<Self>) {
        let mut rx = self.d.events.subscribe();
        loop {
            let next = self.tick().await;
            let wait = next.map(|t| (t - self.now()).to_std().unwrap_or_default());
            let changed = async {
                loop {
                    match rx.recv().await {
                        Ok(AgentEvent::SettingsChanged { .. }) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => return,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => std::future::pending::<()>().await,
                        Ok(_) => {}
                    }
                }
            };
            let sleep = async {
                match wait {
                    Some(d) => tokio::time::sleep(d).await,
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                _ = self.wake.notified() => {}
                _ = changed => {}
                _ = sleep => {}
            }
        }
    }

    /// One step: follow the setting, end what ran out, read the watch that is due (if any), and say when to look again (`None`: idle).
    pub async fn tick(&self) -> Option<DateTime<Utc>> {
        let enabled = (self.d.settings)().enabled;
        self.sync(self.now(), enabled);
        if enabled {
            if let Some(id) = self.pick(self.now()) {
                self.poll(&id).await;
            }
        }
        let now = self.now();
        let mut g = self.inner.lock().unwrap();
        let Inner { file, pace, .. } = &mut *g;
        poll::next_due(file, enabled, pace, now)
    }

    /// The setting off pauses every watch (`off`); on again, or a pause that has run out, goes on. A watch past its time ends.
    /// A clock set back never silences a watch: a time further ahead than any wait KAgent sets is brought back (`clamp`).
    fn sync(&self, now: DateTime<Utc>, enabled: bool) {
        let mut out = Out::default();
        let mut g = self.inner.lock().unwrap();
        let mut changed = clamp(&mut g, now);
        let mut login = false;
        for w in g.file.watches.iter_mut().filter(|w| w.state.active()) {
            if !enabled {
                if w.state == WatchState::Watching {
                    w.state = WatchState::Paused { code: code::OFF.into(), until: None };
                    changed = true;
                }
            } else if now >= w.ends_at {
                end(w, code::TIME_LIMIT, &mut out);
                changed = true;
            } else if let WatchState::Paused { code: c, until } = &w.state {
                let off = c == code::OFF && until.is_none();
                if off || until.is_some_and(|u| u <= now) {
                    login |= c == code::NOT_LOGGED_IN || c == code::GH_MISSING;
                    w.state = WatchState::Watching;
                    w.next_at = now;
                    changed = true;
                }
            }
        }
        g.pace.auth_needed |= login;
        if changed {
            self.persist(&mut g, now, true);
        }
        drop(g);
        out.flush(self);
    }

    /// The earliest watch that is due, when the hour's calls leave room for a poll.
    fn pick(&self, now: DateTime<Utc>) -> Option<String> {
        let mut g = self.inner.lock().unwrap();
        let need = g.pace.calls_needed();
        if !g.pace.room_for(now, need) {
            return None;
        }
        g.file.watches.iter().filter(|w| w.state == WatchState::Watching && w.next_at <= now).min_by_key(|w| w.next_at).map(|w| w.id.clone())
    }

    /// One `gh` call: its time is counted and stored before the process starts, so a crash right after it still counts it.
    async fn call(&self, c: GhCall) -> Result<GhOut, Failed> {
        let now = self.now();
        {
            let mut g = self.inner.lock().unwrap();
            g.pace.record(now);
            self.persist(&mut g, now, true);
        }
        self.d.runner.run(&c).await
    }

    /// One poll: the login when it is due, the pull request, and for an open one its required checks and its review threads, serially.
    async fn poll(&self, id: &str) {
        let Some(w) = self.inner.lock().unwrap().file.watches.iter().find(|w| w.id == id && w.state == WatchState::Watching).cloned() else { return };
        let auth = self.inner.lock().unwrap().pace.auth_needed;
        if auth {
            if let Err(f) = self.call(GhCall::AuthStatus).await {
                return self.failed(id, f);
            }
            self.inner.lock().unwrap().pace.auth_needed = false;
        }
        let view = match self.call(GhCall::View(w.repo.clone(), w.number)).await {
            Ok(o) => reading::parse_view(&o.stdout),
            Err(f) => return self.failed(id, f),
        };
        let view = match view {
            Ok(v) => v,
            Err(e) => return self.failed(id, Failed { failure: Failure::Error, detail: e }),
        };
        if !view.belongs(u64::from(w.number.get()), &w.branch) {
            return self.finish_with(id, |w, out| end(w, code::NOT_KAGENTS, out));
        }
        let open = !matches!(view.state, PrState::Merged | PrState::Closed);
        let (mut checks, mut threads): (Result<Vec<CheckRow>, String>, Result<Threads, String>) = (Ok(Vec::new()), Err(String::new()));
        if open {
            checks = match self.call(GhCall::Checks(w.repo.clone(), w.number)).await {
                Ok(o) if o.no_checks => Ok(Vec::new()),
                Ok(o) => reading::parse_checks(&o.stdout),
                Err(f) if is_global(&f) => return self.failed(id, f),
                Err(f) => Err(f.detail),
            };
            threads = match self.call(GhCall::Threads(w.repo.clone(), w.number)).await {
                Ok(o) => reading::parse_threads(&o.stdout),
                Err(f) if is_global(&f) => return self.failed(id, f),
                Err(f) => Err(f.detail),
            };
        }
        self.record(id, &view, &checks, &threads, open);
    }

    fn finish_with(&self, id: &str, f: impl FnOnce(&mut Watch, &mut Out)) {
        let now = self.now();
        let mut out = Out::default();
        let mut g = self.inner.lock().unwrap();
        if let Some(w) = g.file.watches.iter_mut().find(|w| w.id == id && w.state.active()) {
            f(w, &mut out);
        }
        self.persist(&mut g, now, true);
        drop(g);
        out.flush(self);
    }

    /// A reading: the verdict, the state of the watch, and a notice when the state is news.
    fn record(&self, id: &str, view: &reading::View, checks: &Result<Vec<CheckRow>, String>, threads: &Result<Threads, String>, open: bool) {
        let now = self.now();
        let mut out = Out::default();
        let mut g = self.inner.lock().unwrap();
        let low = threads.as_ref().ok().and_then(|t| t.rate.clone()).filter(|r| r.remaining < LOW_REMAINING);
        let Some(w) = g.file.watches.iter_mut().find(|w| w.id == id && w.state.active()) else { return };
        let st = verdict(view, checks, threads, w.unknown_reads, w.pushed.as_deref(), now);
        w.unknown_reads = if st.computing() { w.unknown_reads.saturating_add(1) } else { 0 };
        (w.errors, w.not_found_reads, w.checked_at) = (0, 0, Some(now));
        w.next_at = now + Duration::seconds(poll::MIN_INTERVAL_SECS);
        w.base = view.base_shown.clone();
        w.last_error = if open { [checks.as_ref().err(), threads.as_ref().err()].into_iter().flatten().cloned().collect::<Vec<_>>().join(" ") } else { String::new() };
        let mut important = w.status.as_ref().map(|s| &s.key) != Some(&st.key);
        match st.verdict {
            Verdict::Merged => end(w, code::MERGED, &mut out),
            Verdict::Closed => end(w, code::CLOSED, &mut out),
            Verdict::Ready | Verdict::Blocked if w.notified.as_deref() != Some(st.key.as_str()) => {
                out.events.extend(notice::status_notice(w, &st));
                w.notified = Some(st.key.clone());
                important = true;
            }
            _ => {}
        }
        w.status = Some(st);
        if g.file.pause_notified.take().is_some() {
            out.events.push(notice::recovery_notice());
            important = true;
        }
        if low.is_none() {
            g.pace.limit_repeats = 0;
        }
        if let Some(r) = low {
            let (until, repeats) = poll::limit_until(r.reset_at, now, g.pace.limit_repeats);
            g.pace.limit_repeats = repeats;
            self.pause_all(&mut g, code::RATE_LIMITED, until, "GitHub's rate limit is nearly used", &mut out);
            important = true;
        }
        self.persist(&mut g, now, important);
        drop(g);
        out.flush(self);
    }

    /// A call that gave no answer: a login, a missing `gh` or a rate limit holds every watch; anything else counts against this one.
    fn failed(&self, id: &str, f: Failed) {
        let now = self.now();
        let mut out = Out::default();
        let mut g = self.inner.lock().unwrap();
        if is_global(&f) {
            let (cause, until) = match f.failure {
                Failure::NotLoggedIn => (code::NOT_LOGGED_IN, now + Duration::seconds(poll::AUTH_RETRY_SECS)),
                Failure::GhMissing => (code::GH_MISSING, now + Duration::seconds(poll::AUTH_RETRY_SECS)),
                _ => {
                    let (until, repeats) = poll::limit_until(None, now, g.pace.limit_repeats);
                    g.pace.limit_repeats = repeats;
                    (code::RATE_LIMITED, until)
                }
            };
            g.pace.auth_needed |= cause != code::RATE_LIMITED;
            let detail = if cause == code::NOT_LOGGED_IN && self.d.runner.config_dir_refused() { notice::CONFIG_DIR_TEXT.to_string() } else { f.detail.clone() };
            self.pause_all(&mut g, cause, until, &detail, &mut out);
        } else if let Some(w) = g.file.watches.iter_mut().find(|w| w.id == id && w.state.active()) {
            w.last_error = f.detail.clone();
            w.errors = w.errors.saturating_add(1);
            w.not_found_reads = if f.failure == Failure::NotFound { w.not_found_reads + 1 } else { 0 };
            if w.not_found_reads >= NOT_FOUND_END {
                end(w, code::NOT_FOUND, &mut out);
            } else if w.errors >= ERRORS_PAUSE {
                w.state = WatchState::Paused { code: code::ERRORS.into(), until: None };
                out.events.push(notice::errors_notice(w));
            } else {
                w.next_at = now + poll::backoff(w.errors);
            }
        }
        self.persist(&mut g, now, true);
        drop(g);
        out.flush(self);
    }

    /// Every watch that reads waits for `until`; the owner is told once per cause.
    fn pause_all(&self, g: &mut Inner, cause: &str, until: DateTime<Utc>, detail: &str, out: &mut Out) {
        for w in g.file.watches.iter_mut().filter(|w| w.state == WatchState::Watching) {
            w.state = WatchState::Paused { code: cause.into(), until: Some(until) };
            w.last_error = detail.to_string();
        }
        if g.file.pause_notified.as_deref() != Some(cause) {
            if let Some(ev) = notice::pause_notice(cause, self.d.runner.config_dir_refused()) {
                out.events.push(ev);
                g.file.pause_notified = Some(cause.to_string());
            }
        }
    }
}
