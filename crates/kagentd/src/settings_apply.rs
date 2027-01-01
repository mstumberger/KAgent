//! One way to change settings: the body of `PUT /api/settings`, shared with the
//! `settings` tool (docs/specs/voice-control.md section 1). Validates, applies the side
//! effects, saves, and sends `settingsChanged`.

use std::path::Path;
use std::sync::{Arc, RwLock};

use serde_json::Value;

use kagent_core::protocol::AgentEvent;
use kagent_providers::ProviderStore;

use crate::server::{bad_request, HttpError};
use crate::settings::Settings;
use crate::AppState;

mod notes;

/// The part of a change that needs no daemon: the role check of the models, the patch (all
/// or nothing) and the save. `locked` runs under the settings lock, after the patch and
/// before the save (the side effects that must see the new values). A patch that cannot be
/// saved is undone. Returns the stored settings.
pub fn patch_and_save(
    settings: &RwLock<Settings>,
    providers: &ProviderStore,
    path: &Path,
    mut patch: Value,
    locked: impl FnOnce(&Settings),
) -> Result<Settings, HttpError> {
    // Whoever asks: remote access has a route of its own (remote.md section 3.2).
    if patch.get("remote").is_some() {
        return Err(bad_request("remote access is changed in Settings -> Remote access"));
    }
    let seen = crate::seccheck::revision::take(&mut patch)?;
    // security-checks.md sections 4 and 19: the switch, `cloudReports` and `signs` only; the targets have routes of their own, with their rules.
    if let Some(section) = patch.get(crate::seccheck::settings::KEY) {
        if !section.as_object().is_some_and(|o| o.keys().all(|k| k == "enabled" || k == "cloudReports" || k == "signs")) {
            return Err(bad_request("settings.seccheck: only enabled, cloudReports and signs are changed here; targets are added and removed in Settings -> Security checks"));
        }
    }
    // A model must have the role of the job it is given (models.md section 4).
    crate::api::check_model_roles(providers, &patch)?;
    // Routes (routes.md section 1): every entry's model exists and can do the job.
    crate::routes::settings::check_models(providers, &patch).map_err(bad_request)?;
    // The worker model of the subagents (agents.md section 2a): a chat model the providers know.
    crate::agent_api::settings::check_worker_model(providers, &patch).map_err(bad_request)?;
    let wants_autostart = patch.get("startup").and_then(|v| v.get("autostart")).and_then(Value::as_bool);
    let mut s = settings.write().unwrap();
    // What was asked before this can take a while: a phone that was taken out meanwhile saves nothing any more.
    crate::seccheck::settings_put::still_here()?;
    crate::seccheck::revision::check(seen.as_deref(), &s)?;
    let before = s.clone();
    s.patch(patch).map_err(bad_request)?;
    locked(&s);
    if let Err(e) = s.save(path) {
        *s = before;
        return Err(crate::api::internal(e));
    }
    if let Some(want) = wants_autostart {
        if want != s.startup.autostart {
            return Err(bad_request("startup.autostart patch did not apply"));
        }
    }
    Ok(s.clone())
}

/// Apply a settings patch all or nothing; returns the stored settings. The owner's change on the screen
/// (`PUT /api/settings`): the turns that run are told (agent-loop.md C.2).
pub async fn apply(st: &Arc<AppState>, patch: Value) -> Result<Value, HttpError> {
    let before = serde_json::to_value(&*st.settings.read().unwrap()).unwrap_or(Value::Null);
    let after = apply_quiet(st, patch).await?;
    if let Some(text) = notes::note_text(&before, &after) {
        st.agent.note_running(kagent_core::agent::notes::NoteKind::Setting, "settings", &text);
    }
    Ok(after)
}

/// The same change without a note: the `settings` tool's own (the model made it and has the result).
pub async fn apply_quiet(st: &Arc<AppState>, patch: Value) -> Result<Value, HttpError> {
    let wants_autostart = patch.get("startup").and_then(|v| v.get("autostart")).and_then(Value::as_bool);
    // A read-only calendar cannot be the default (calendar.md section 2): refused here, where the account can be asked.
    st.calendar.check_default(&patch).await.map_err(bad_request)?;
    // A change of the models folder (models-folder.md section 8): nothing busy, the folder exists and is safe, before anything is saved.
    let folder_now = st.settings.read().unwrap().models_config().dir;
    let new_folder = crate::local_models::folder_http::asked_dir(&patch, &folder_now);
    if let Some(dir) = &new_folder {
        crate::local_models::folder_http::precheck(st, dir).await?;
    }
    let path = crate::paths::Paths::resolve().settings();
    patch_and_save(&st.settings, &st.providers, &path, patch, |s| {
        st.agent.permissions().set_mode(s.permission_mode);
        st.agent.permissions().set_rules(s.rules.clone());
        st.agent.permissions().set_overrides(crate::settings::parse_overrides(&s.tool_overrides, &st.tool_names()));
        st.agent.set_tool_groups(Some(s.tool_groups.clone()));
        kagent_core::safety::talk::set_hotkeys(&s.voice_hotkeys());
        *st.services.desktop.write().unwrap() = s.desktop_prefs();
        if let Some(q) = s.extra.get("watchers").and_then(|w| w.get("quietHours")).and_then(Value::as_str) {
            st.alerts.set_quiet_hours(q);
        }
        // The kill switch and the caps of blocking at the router (network-guard.md section 9) hold from the next block on.
        st.net.set_blocking(crate::net::guard::settings::blocking(s));
        st.net.set_detect(crate::net::guard::settings::detect(s));
    })?;
    // The router stops and starts again from the new models folder, which is pinned.
    if new_folder.is_some() {
        st.local_models.after_folder_change().await;
    }
    // The built-in weekly health check follows `health.weekly` (health.md section 9.1).
    crate::health_weekly::after_settings(st);
    // The self queue's built-in task follows `selfQueue` (factory.md section 10.1).
    crate::self_queue::after_settings(st);
    crate::footprint_growth::after_settings(st);
    // The listed kubeconfig files are credentials (kubernetes.md section 8).
    crate::kube::after_settings(&st.settings.read().unwrap());
    st.windows.set_policy(st.settings.read().unwrap().footprint_config().window_policy());
    crate::power_loop::after_settings(st);
    // At most `subagents.maxConcurrent` subagents run at once (agents.md section 2).
    let max_children = st.settings.read().unwrap().subagents_config().max_concurrent;
    st.agent.set_max_concurrent_children(max_children as usize).await;
    // The worker model and the minutes of silence of the subagents (agents.md section 2a).
    st.agent.set_worker_rules(st.settings.read().unwrap().agents_config().worker_rules());
    // At most `workflows.maxRuns` runs are active at once (workflows.md section 3.4).
    // A change of the memory's embedding model makes every vector stale: they are made again (memory.md section 9).
    st.memory.sync_in_background();
    let workflows = st.settings.read().unwrap().workflows_config();
    st.runs.set_max_runs(workflows.max_runs);
    st.runs.set_continue_after_limit(workflows.continue_after_limit);
    st.runs.set_backtest_min_free_gb(workflows.backtest.min_free_gb);
    st.runs.set_push(workflows.push);
    // A switch, a cap or a rule that changed may let a waiting ticket start, or take it out (factory.md section 12.5).
    st.desk.wake();
    // Apply the systemd user unit change outside the settings lock (spawns
    // systemctl; slow paths must never hold the lock).
    if let Some(want) = wants_autostart {
        tokio::task::spawn_blocking(move || crate::startup::apply_requested(want));
    }
    let settings = st.settings.read().unwrap().clone();
    let _ = st.events.send(AgentEvent::SettingsChanged {
        settings: serde_json::to_value(&settings).unwrap_or(Value::Null),
    });
    Ok(serde_json::to_value(settings).unwrap_or(Value::Null))
}

/// The daemon as the `settings` tool sees it.
pub struct Host(pub Arc<AppState>);

#[async_trait::async_trait]
impl crate::settings_tool::SettingsHost for Host {
    fn settings(&self) -> Settings {
        self.0.settings.read().unwrap().clone()
    }
    fn providers(&self) -> &ProviderStore {
        &self.0.providers
    }
    fn seccheck_changed_outside(&self) -> bool {
        self.0.seccheck.changed_outside()
    }
    async fn apply(&self, patch: Value) -> Result<(), String> {
        apply_quiet(&self.0, patch).await.map(|_| ()).map_err(|e| e.2)
    }
}
