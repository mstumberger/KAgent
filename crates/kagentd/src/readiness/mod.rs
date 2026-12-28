//! Pull request readiness (pr-readiness.md, OH-6): KAgent watches a pull request one of its runs pushed, with the owner's own `gh`
//! login and read only, and says when it is ready or what is in the way. Off by default.
//!
//! `Readiness` holds the watches (`store.rs`), the pace (`poll.rs`) and the guard's runner (`gh.rs`). One loop reads one watch at a
//! time (`step.rs`); the routes (a later part) start, check and stop watches. Nothing here writes to GitHub.

pub mod gh;
pub mod http;
pub mod notice;
pub mod poll;
pub mod reading;
pub mod settings;
pub mod store;
mod step;
pub mod values;
pub mod verdict;
mod view;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use kagent_core::audit::{AuditKind, AuditLog};
use kagent_core::protocol::AgentEvent;
use serde_json::Value;
use tokio::sync::{broadcast, Notify};

use gh::{PrNumber, Repo, Runner};
use settings::PrReadiness;
use store::{code, Store, StoreFile, Watch, WatchState, MAX_WATCHES};

pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;
pub type SettingsFn = Arc<dyn Fn() -> PrReadiness + Send + Sync>;

/// What the watches need from the daemon.
pub struct Deps {
    /// `<data>/readiness`.
    pub dir: PathBuf,
    pub settings: SettingsFn,
    pub events: broadcast::Sender<AgentEvent>,
    pub audit: Option<Arc<AuditLog>>,
    pub runner: Arc<Runner>,
    pub clock: Clock,
}

pub(super) struct Inner {
    pub file: StoreFile,
    pub pace: poll::Pace,
    pub last_save: Option<DateTime<Utc>>,
}

pub struct Readiness {
    pub(super) d: Deps,
    pub(super) store: Store,
    pub(super) inner: Mutex<Inner>,
    pub(super) wake: Notify,
}

/// A watch the owner asked for; the route has checked every part against KAgent's own push record.
#[derive(Debug)]
pub struct NewWatch {
    pub run: String,
    pub run_title: String,
    pub task: String,
    pub repo: Repo,
    pub number: PrNumber,
    pub branch: String,
    pub pushed: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartError {
    TooMany,
    Already,
}

impl StartError {
    pub fn words(self) -> String {
        match self {
            StartError::TooMany => format!("{MAX_WATCHES} pull requests are watched already: stop one first"),
            StartError::Already => "this task's pull request is watched already".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckError {
    NoWatch,
    /// Seconds to wait: it was read under a minute ago, or a rate limit holds every watch.
    Wait(i64),
    /// The hour's calls are used; the time when some are free again.
    Cap(DateTime<Utc>),
}

impl Readiness {
    /// The guard, for the poll of the event triggers: one `gh` at a time over both.
    pub fn runner(&self) -> Arc<Runner> {
        self.d.runner.clone()
    }

    pub fn new(d: Deps) -> Readiness {
        let store = Store::new(&d.dir);
        let file = store.load();
        let pace = poll::Pace::restored(file.call_times.clone(), (d.clock)());
        Readiness { d, store, inner: Mutex::new(Inner { file, pace, last_save: None }), wake: Notify::new() }
    }

    /// Loads the watches (each due a little after the start, never all at once) and starts the loop.
    pub fn start(d: Deps) -> Arc<Readiness> {
        let me = Arc::new(Readiness::new(d));
        me.stagger();
        let looped = me.clone();
        tokio::spawn(async move { looped.run_loop().await });
        me
    }

    /// The setting, read now.
    pub fn enabled(&self) -> bool {
        (self.d.settings)().enabled
    }

    pub(super) fn now(&self) -> DateTime<Utc> {
        (self.d.clock)()
    }

    pub(super) fn audit(&self, data: Value) {
        if let Some(a) = &self.d.audit {
            if let Err(e) = a.append(AuditKind::Change, "readiness", data) {
                tracing::warn!("audit append failed: {e:#}");
            }
        }
    }

    pub(super) fn tell(&self, ev: AgentEvent) {
        let _ = self.d.events.send(ev);
    }

    /// Writes the file now (`important`: a state, a key or a pause changed) or when a minute has passed since the last write.
    pub(super) fn persist(&self, g: &mut Inner, now: DateTime<Utc>, important: bool) {
        if important || g.last_save.is_none_or(|t| now - t >= Duration::seconds(60)) {
            g.file.call_times = g.pace.times();
            self.store.save(&g.file);
            g.last_save = Some(now);
        }
    }

    fn stagger(&self) {
        let now = self.now();
        let mut g = self.inner.lock().unwrap();
        for (i, w) in g.file.watches.iter_mut().filter(|w| w.state == WatchState::Watching).enumerate() {
            w.next_at = now + Duration::seconds(poll::FIRST_DELAY_SECS + 5 * i as i64);
        }
    }

    /// The owner's click: a watch of a pushed task's pull request. The route has done the checks of section 4; the count and the
    /// "one per task" rule are here.
    pub fn start_watch(&self, n: NewWatch) -> Result<Watch, StartError> {
        let now = self.now();
        let days = i64::from((self.d.settings)().max_days);
        let id = format!("{}/{}", n.run, n.task);
        let mut g = self.inner.lock().unwrap();
        if g.file.watches.iter().any(|w| w.id == id && w.state.active()) {
            return Err(StartError::Already);
        }
        if g.file.watches.iter().filter(|w| w.state.active()).count() >= MAX_WATCHES {
            return Err(StartError::TooMany);
        }
        g.file.watches.retain(|w| w.id != id);
        let w = Watch {
            id,
            run: n.run,
            task: n.task,
            run_title: kagent_core::workflow::worktree::clean_line(&n.run_title, 80),
            repo: n.repo,
            number: n.number,
            branch: n.branch,
            pushed: n.pushed,
            started: now,
            ends_at: now + Duration::days(days),
            state: WatchState::Watching,
            status: None,
            unknown_reads: 0,
            errors: 0,
            not_found_reads: 0,
            next_at: now,
            checked_at: None,
            notified: None,
            last_error: String::new(),
            base: String::new(),
        };
        g.file.watches.push(w.clone());
        g.pace.auth_needed = true;
        self.persist(&mut g, now, true);
        drop(g);
        self.audit(notice::audit_data(&w, "watch", "started"));
        self.wake.notify_one();
        Ok(w)
    }

    /// The owner's Stop: the watch ends `stopped`, with no notice.
    pub fn stop(&self, run: &str, task: &str) -> Option<Watch> {
        let now = self.now();
        let id = format!("{run}/{task}");
        let mut g = self.inner.lock().unwrap();
        let w = g.file.watches.iter_mut().find(|w| w.id == id && w.state.active())?;
        w.state = WatchState::Ended { code: code::STOPPED.into() };
        let w = w.clone();
        self.persist(&mut g, now, true);
        drop(g);
        self.audit(notice::audit_data(&w, "stop", code::STOPPED));
        Some(w)
    }

    /// The owner's Check now: the watch is due at once (a paused one goes on), unless it was read under a minute ago, a rate limit
    /// holds it or the hour's calls are used. The reading itself is done by the loop.
    pub fn check_now(&self, run: &str, task: &str) -> Result<Watch, CheckError> {
        let now = self.now();
        let id = format!("{run}/{task}");
        let mut g = self.inner.lock().unwrap();
        let i = g.file.watches.iter().position(|w| w.id == id && w.state.active()).ok_or(CheckError::NoWatch)?;
        let w = &g.file.watches[i];
        if let Some(t) = w.checked_at.filter(|t| now - *t < Duration::seconds(poll::CHECK_NOW_WAIT_SECS)) {
            return Err(CheckError::Wait((poll::CHECK_NOW_WAIT_SECS - (now - t).num_seconds()).max(1)));
        }
        let limited = match &w.state {
            WatchState::Paused { code: c, until: Some(u) } if c == code::RATE_LIMITED && *u > now => Some(*u),
            _ => None,
        };
        if let Some(u) = limited {
            return Err(CheckError::Wait((u - now).num_seconds().max(1)));
        }
        let login = matches!(&w.state, WatchState::Paused { code: c, .. } if c == code::GH_MISSING || c == code::NOT_LOGGED_IN);
        if login {
            g.pace.auth_needed = true;
        }
        let need = g.pace.calls_needed();
        if !g.pace.room_for(now, need) {
            return Err(CheckError::Cap(g.pace.free_at(now, need)));
        }
        let w = &mut g.file.watches[i];
        w.state = WatchState::Watching;
        w.errors = 0;
        w.next_at = now;
        let w = w.clone();
        self.persist(&mut g, now, true);
        drop(g);
        self.wake.notify_one();
        Ok(w)
    }

    /// What the `workflow_status` tool reads (pr-readiness.md section 9): the stored lines of a run, or why not while watching is off.
    pub fn tool_lines(self: &Arc<Self>) -> kagent_core::tools::workflow_pulls::ReadinessLines {
        let me = self.clone();
        Arc::new(move |run: &str| if me.enabled() { Ok(me.lines_for(run)) } else { Err("watching pull requests is off".to_string()) })
    }

    /// Read only, no `gh`: the stored sentences of a run's watches, each with the age of its reading (pr-readiness.md section 9).
    pub fn lines_for(&self, run: &str) -> Vec<String> {
        let now = self.now();
        let g = self.inner.lock().unwrap();
        g.file.watches.iter().filter(|w| w.run == run).map(|w| view::line(w, now)).collect()
    }
}

/// The guard's runner over `cwd`, or, when that folder cannot be made, one that answers like a `gh` that cannot be used and says why
/// (logged once here): a feature that is off by default never stops the daemon (pr-readiness.md section 5.4).
pub fn daemon_runner(program: gh::ProgramSource, cwd: PathBuf, base_env: Vec<(std::ffi::OsString, std::ffi::OsString)>, redact: Option<kagent_core::tool::Redactor>) -> Runner {
    match Runner::new(program, cwd.clone(), base_env, redact) {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("pull request watching cannot use gh: its folder {} could not be made: {e}", cwd.display());
            Runner::unusable(format!("KAgent could not make its own empty folder for it ({}): {e}", cwd.display()))
        }
    }
}

/// The daemon's watches: `gh` from the daemon's PATH (looked up at each call, refused when others can write it), the daemon's own
/// environment as the base the guard filters, the redactor read at call time, the setting read at each step. Never fails.
pub fn start_daemon(
    data: &std::path::Path,
    settings: Arc<std::sync::RwLock<crate::settings::Settings>>,
    events: broadcast::Sender<AgentEvent>,
    audit: Arc<AuditLog>,
    services: Arc<kagent_core::tool::ToolServices>,
) -> Arc<Readiness> {
    let redact: kagent_core::tool::Redactor = Arc::new(move |text: &str| match services.redact.read().ok().and_then(|r| r.clone()) {
        Some(f) => f(text),
        None => text.to_string(),
    });
    let path_var = std::env::var_os("PATH");
    let program: gh::ProgramSource = Arc::new(move || gh::program(path_var.clone()));
    let dir = data.join("readiness");
    let runner = Arc::new(daemon_runner(program, dir.join("cwd"), std::env::vars_os().collect(), Some(redact)));
    let settings: SettingsFn = Arc::new(move || settings.read().unwrap().workflows_config().pr_readiness);
    Readiness::start(Deps { dir, settings, events, audit: Some(audit), runner, clock: Arc::new(Utc::now) })
}

#[cfg(test)]
mod harness_tests;
#[cfg(test)]
mod http_tests;
#[cfg(test)]
mod pace_tests;
#[cfg(test)]
mod poll_tests;
#[cfg(test)]
mod restart_tests;
#[cfg(test)]
mod verdict_tests;
#[cfg(test)]
mod walk_tests;
