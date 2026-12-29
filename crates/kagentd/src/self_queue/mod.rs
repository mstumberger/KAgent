//! The self queue (factory flow part 8, factory.md section 10): on the weekend KAgent reviews its week and plans the accepted `self`
//! tickets through the desk, ONE outcome at the end, and builds nothing. `plan.rs` is the weekend and "work on your todo", `bar.rs` the
//! bar of a self build (security work: a worktree on `self/<key>-<slug>`, never the daemon's checkout, the caps), `after.rs` the second
//! check on the real diff, `store.rs` the files, `settings.rs` the protected section, `http.rs` the card's route.

pub mod after;
pub mod bar;
pub mod http;
pub mod plan;
pub mod settings;
pub mod store;

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_bar;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock, Weak};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Local};

use crate::review::Review;
use crate::settings::Settings;
use crate::tasks::store::{Builtin, TaskStore, KIND_SELF, SELF_QUEUE, SELF_QUEUE_ID};
use crate::tickets::desk::Desk;
use crate::tickets::outcome::Outcomes;
use crate::tickets::Tickets;
use crate::AppState;

pub const OFF: &str = "the self queue is off (selfQueue.enabled)";
pub const BUSY: &str = "the self queue is planning already";
const TITLE: &str = "Self queue: the weekend plans";
const WHAT: &str = "On the weekend KAgent reviews its week's sessions and plans the accepted self tickets through the desk (Claude Code in plan mode, on your subscription). Nothing is built before you say so. Set it up on Settings -> Coding agents -> Ticket plans.";

/// The clock of the queue (a test passes its own).
pub type Clock = Arc<dyn Fn() -> DateTime<Local> + Send + Sync>;
/// Where the daemon was built from: the checkouts and its executable (factory.md section 10.7; a test passes its own).
pub type Origin = Arc<dyn Fn() -> bar::Built + Send + Sync>;

pub struct SelfQueue {
    pub(crate) desk: Arc<Desk>,
    pub(crate) review: Arc<Review>,
    pub(crate) tickets: Arc<Tickets>,
    settings: Arc<RwLock<Settings>>,
    pub(crate) files: store::Files,
    pub(crate) outcomes: OnceLock<Arc<Outcomes>>,
    pub(crate) engine: OnceLock<Arc<kagent_core::workflow::Engine>>,
    pub(crate) now: Clock,
    pub(crate) origin: Origin,
    /// One weekend run or "work on your todo" at a time.
    running: AtomicBool,
    /// How often a plan run's end is looked for, and how long one plan is waited for.
    poll_ms: AtomicU64,
    pub(crate) plan_limit: Duration,
    me: Weak<SelfQueue>,
}

/// Clears the running flag however a run ends.
pub(crate) struct Running<'a>(&'a AtomicBool);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl SelfQueue {
    pub fn new(desk: Arc<Desk>, review: Arc<Review>, tickets: Arc<Tickets>, settings: Arc<RwLock<Settings>>, dir: PathBuf, now: Clock, origin: Origin) -> Arc<Self> {
        let q = Arc::new_cyclic(|me| Self { desk: desk.clone(), review, tickets, settings, files: store::Files { dir }, outcomes: OnceLock::new(), engine: OnceLock::new(), now, origin, running: AtomicBool::new(false), poll_ms: AtomicU64::new(2000), plan_limit: Duration::from_secs(60 * 60), me: me.clone() });
        desk.attach_self_bar(q.clone());
        q.tickets.attach_self_queue(&q);
        q
    }

    /// How often a plan run's end is looked for (a test makes it short).
    pub fn set_poll(&self, poll: Duration) {
        self.poll_ms.store(poll.as_millis() as u64, Ordering::SeqCst);
    }

    pub(crate) fn poll(&self) -> Duration {
        Duration::from_millis(self.poll_ms.load(Ordering::SeqCst))
    }

    pub fn attach_outcomes(&self, outcomes: Arc<Outcomes>) {
        let _ = self.outcomes.set(outcomes);
    }

    pub fn attach_engine(&self, engine: Arc<kagent_core::workflow::Engine>) {
        let _ = self.engine.set(engine);
    }

    pub fn config(&self) -> settings::SelfSection {
        self.settings.read().unwrap().self_queue_config()
    }

    pub(crate) fn me(&self) -> Option<Arc<SelfQueue>> {
        self.me.upgrade()
    }

    pub(crate) fn take(&self) -> Result<Running<'_>, String> {
        self.running.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).map_err(|_| BUSY.to_string())?;
        Ok(Running(&self.running))
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl crate::tasks::runner::SelfJob for SelfQueue {
    async fn weekend(&self, _task: &crate::tasks::store::Task) -> Result<String, String> {
        self.weekend_at((self.now)()).await
    }
}

/// Write the built-in task from the settings (made when the file lacks it). True when it changed.
pub fn sync_task(store: &TaskStore, cfg: &settings::SelfSection, now: DateTime<Local>) -> bool {
    let Ok(Some(schedule)) = crate::tasks::schedule::parse(&cfg.schedule_text(), now) else { return false };
    store.sync_builtin(Builtin { key: SELF_QUEUE, id: SELF_QUEUE_ID, title: TITLE, what: WHAT, kind: KIND_SELF, schedule, enabled: cfg.enabled }, now)
}

/// At the start of the daemon: the task from the settings, the switch of the Tasks page written back to them, and the check after builds.
pub fn start(st: &Arc<AppState>) {
    sync_task(&st.tasks, &st.settings.read().unwrap().self_queue_config(), Local::now());
    let state = st.clone();
    st.tasks.set_builtin_hook(Arc::new(move |name, on| {
        if name != SELF_QUEUE {
            return;
        }
        let state = state.clone();
        // The setting is the truth: the owner's switch on the Tasks page is a settings change like any other.
        tokio::spawn(async move {
            if let Err(e) = crate::settings_apply::apply_quiet(&state, serde_json::json!({"selfQueue": {"enabled": on}})).await {
                tracing::warn!("the self queue could not be switched: {}", e.2);
            }
        });
    }));
    st.self_queue.follow(st.events.subscribe());
}

/// After a settings change: the task follows the settings.
pub fn after_settings(st: &Arc<AppState>) {
    sync_task(&st.tasks, &st.settings.read().unwrap().self_queue_config(), Local::now());
}
