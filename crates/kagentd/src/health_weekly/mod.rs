//! The weekly health check (docs/specs/health.md section 9): a built-in task that runs the collectors with no model call and tells the owner
//! once when something crossed a threshold. `settings` is the section, `run` one check, `announce` the notice, `check` the daemon's side
//! (the task runner's `CheckRunner`), `http` the routes of the card.

pub mod announce;
pub mod check;
pub mod http;
pub mod run;
pub mod settings;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_task;

use std::sync::Arc;

use chrono::Local;

use crate::tasks::schedule;
use crate::tasks::store::{Builtin, TaskStore, KIND_HEALTH, WEEKLY_HEALTH, WEEKLY_HEALTH_ID};
use crate::AppState;

pub use check::Check;
pub use settings::{HealthSection, WeeklySection};

const TITLE: &str = "Weekly health check";
const WHAT: &str = "Runs the health check (crashes, failed units, disk, memory, the journal) with no model, and tells you once when something crossed a threshold. Set it up on System -> Health check.";

/// Write the built-in task from the settings (made when the file lacks it). True when it changed.
pub fn sync_task(store: &TaskStore, cfg: &WeeklySection) -> bool {
    let now = Local::now();
    let Ok(Some(schedule)) = schedule::parse(&cfg.schedule_text(), now) else { return false };
    store.sync_builtin(Builtin { key: WEEKLY_HEALTH, id: WEEKLY_HEALTH_ID, title: TITLE, what: WHAT, kind: KIND_HEALTH, schedule, enabled: cfg.enabled }, now)
}

/// At the start of the daemon: the task from the settings, and the switch of the Tasks page written back to them.
pub fn start(st: &Arc<AppState>) {
    check::restore(st);
    sync_task(&st.tasks, &st.settings.read().unwrap().health_config().weekly);
    let state = st.clone();
    st.tasks.set_builtin_hook(Arc::new(move |name, on| {
        if name != WEEKLY_HEALTH {
            return;
        }
        let state = state.clone();
        // The setting is the truth: a switch of the Tasks page is a settings change like any other (its own task is synced by it).
        tokio::spawn(async move {
            if let Err(e) = crate::settings_apply::apply_quiet(&state, serde_json::json!({"health": {"weekly": {"enabled": on}}})).await {
                tracing::warn!("the weekly health check could not be switched: {}", e.2);
            }
        });
    }));
}

/// After a settings change: the task follows the settings.
pub fn after_settings(st: &Arc<AppState>) {
    sync_task(&st.tasks, &st.settings.read().unwrap().health_config().weekly);
}

/// Every pass of the runner loop: a notice the quiet hours held goes when they end.
pub async fn tick(st: &Arc<AppState>) {
    check::release_held(st).await;
}
