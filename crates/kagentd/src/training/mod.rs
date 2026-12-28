//! Training (training.md, D1 to D4): distill a skill into a local model. `types` and `store` are the run's records and folder,
//! `taxonomy` the shipped tasks and the sampler, `control` what the owner's clicks do, `driver` the stages of a run, `view`
//! what the page reads and `http` the routes. Nothing starts without the owner's click, and no tool can start a run.

pub mod budget;
pub mod card;
mod cells;
pub mod code_source;
pub mod control;
mod dataset_import;
mod dataset_rows;
pub mod datasets;
mod driver;
pub mod estimate;
mod eval;
mod generate;
pub mod host;
pub mod http;
// Datasets from the Hugging Face Hub (datasets.md).
pub mod hub;
pub mod prompts;
pub mod pyenv;
pub mod register;
pub mod scores;
pub mod rust_check;
pub mod sandbox;
pub mod settings;
pub mod sources_config;
pub mod store;
pub mod students;
pub mod taxonomy;
pub mod teacher;
mod trainer;
pub mod types;
mod validate;
pub mod view;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use kagent_core::model::ModelClient;
use kagent_core::protocol::AgentEvent;
use kagent_providers::ProviderStore;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use self::store::Store;
use self::types::{Pause, RunState, State};
use crate::settings::Settings;

/// How often a waiting run looks at the clock and the card, and the settings of a run's timing the tests shorten.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub poll: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self { poll: if cfg!(test) { Duration::from_millis(30) } else { Duration::from_secs(15) } }
    }
}

/// The worker of the run that holds the slot.
pub struct Live {
    pub id: String,
    /// Stop starting new work (a pause, or a cancel).
    pub halt: CancellationToken,
    /// Drop what is in flight too (a cancel).
    pub kill: CancellationToken,
    /// Why the worker was halted: the pause it ends in. None with `cancelled` set is a cancel.
    pub why: Mutex<Option<Pause>>,
    pub cancelled: AtomicBool,
    /// The Paired device that started or resumed it (remote.md section 10.2).
    pub by: Option<kagent_core::audit::remote::RemoteOrigin>,
}

pub struct Training {
    pub(crate) store: Store,
    pub(crate) settings: Arc<RwLock<Settings>>,
    /// The owner's providers and their project rules (training.md section 18.3: an excerpt goes only where its folder's rule allows).
    pub(crate) providers: Arc<ProviderStore>,
    /// The model calls of the teacher: the daemon's own client (limits, usage and cost count), a scripted one in the tests.
    pub(crate) client: Arc<dyn ModelClient>,
    /// The local runtime: what is loaded, the card, the clock, the models folder, registering a model.
    pub(crate) host: Arc<dyn host::Host>,
    /// Tests: the command that stands for the trainer's script (a fake that writes checkpoints on a schedule).
    pub(crate) trainer: Mutex<Option<Vec<String>>>,
    /// The setup of the training environment (a job of its own).
    pub(crate) setup: Mutex<pyenv::Setup>,
    /// What is known about a teacher ref: its tools, its place, its price.
    pub(crate) teachers: Teachers,
    pub(crate) events: broadcast::Sender<AgentEvent>,
    /// The states of the runs, in memory; every change is written to the run's folder.
    pub(crate) states: Mutex<HashMap<String, State>>,
    pub(crate) live: Mutex<Option<Arc<Live>>>,
    pub(crate) timing: Timing,
    /// The validator of the tests; the daemon builds its own from the settings and the probe.
    pub(crate) validator: Mutex<Option<Arc<rust_check::Env>>>,
    pub(crate) probes: sandbox::Cached,
    /// Tests: the run pauses (kind `owner`) after this stage, so one stage is tested alone.
    #[cfg(test)]
    pub(crate) stop_after: Mutex<Option<types::Stage>>,
}

impl Training {
    pub fn new(data: &Path, settings: Arc<RwLock<Settings>>, providers: Arc<ProviderStore>, events: broadcast::Sender<AgentEvent>, client: Arc<dyn ModelClient>, host: Arc<dyn host::Host>) -> Arc<Self> {
        let known = providers.clone();
        let teachers: Teachers = Arc::new(move |r| teacher::lookup(&known, r));
        Self::build(data, settings, providers, events, client, teachers, host)
    }

    pub(crate) fn build(
        data: &Path,
        settings: Arc<RwLock<Settings>>,
        providers: Arc<ProviderStore>,
        events: broadcast::Sender<AgentEvent>,
        client: Arc<dyn ModelClient>,
        teachers: Teachers,
        host: Arc<dyn host::Host>,
    ) -> Arc<Self> {
        Arc::new(Self { store: Store::new(data), settings, providers, client, teachers, host, trainer: Mutex::new(None), setup: Mutex::new(pyenv::Setup::default()), events, states: Mutex::new(HashMap::new()), live: Mutex::new(None), timing: Timing::default(), validator: Mutex::new(None), probes: sandbox::Cached::new(), #[cfg(test)] stop_after: Mutex::new(None) })
    }

    /// A run that was live when the daemon stopped comes back paused: nothing starts again without a click.
    pub fn restore(&self) {
        for id in self.store.ids() {
            let Some(mut s) = self.store.state(&id) else { continue };
            if s.state == RunState::Preparing {
                s.state = RunState::Failed;
                s.stage = None;
                s.error = Some("KAgent was restarted while this run's sources were being prepared: start a new run".into());
                let _ = self.store.save(&s);
                continue;
            }
            if s.state.is_live() || (s.state == RunState::Paused && s.pause.as_ref().is_some_and(Pause::is_automatic)) {
                s.stage = s.stage.or(Some(types::Stage::Generating));
                if s.state.is_live() {
                    s.stage = Some(match s.state {
                        RunState::Validating => types::Stage::Validating,
                        RunState::Training => types::Stage::Training,
                        RunState::Evaluating => types::Stage::Evaluating,
                        _ => types::Stage::Generating,
                    });
                }
                s.state = RunState::Paused;
                s.pause = Some(Pause::new("restart", "KAgent was restarted while this run was going: press Resume to continue where it stopped"));
                let _ = self.store.save(&s);
            }
        }
    }

    /// The state of a run (memory first, then the folder).
    pub fn state(&self, id: &str) -> Option<State> {
        if !Store::valid_id(id) {
            return None;
        }
        let mut cache = self.states.lock().unwrap();
        if let Some(s) = cache.get(id) {
            return Some(s.clone());
        }
        let s = self.store.state(id)?;
        cache.insert(id.to_string(), s.clone());
        Some(s)
    }

    /// Change a run's state and write it.
    pub(crate) fn update(&self, id: &str, change: impl FnOnce(&mut State)) -> Option<State> {
        let mut s = self.state(id)?;
        change(&mut s);
        if let Err(e) = self.store.save(&s) {
            tracing::warn!(run = id, "the state of a training run could not be saved: {e}");
        }
        self.states.lock().unwrap().insert(id.to_string(), s.clone());
        Some(s)
    }

    /// A notice to the window at the end of a run (notices.md).
    pub(crate) fn notify(&self, id: &str, level: &str, text: String) {
        let _ = self.events.send(AgentEvent::keyed_notice(level, text, format!("training:{id}")));
    }

    /// The id of the run that holds the slot.
    pub fn live_id(&self) -> Option<String> {
        self.live.lock().unwrap().as_ref().map(|l| l.id.clone())
    }

    #[cfg(test)]
    pub(crate) async fn wait_idle(&self) {
        for _ in 0..24000 {
            if self.live_id().is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the worker did not end");
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_bounds;
#[cfg(test)]
mod tests_code;
#[cfg(test)]
mod tests_code_midrun;
#[cfg(test)]
mod tests_code_send;
#[cfg(test)]
mod tests_datasets;
#[cfg(test)]
mod tests_env;
#[cfg(test)]
mod tests_import;
#[cfg(test)]
mod tests_eval;
#[cfg(test)]
mod tests_generate;
#[cfg(test)]
mod tests_pipeline;
#[cfg(test)]
mod tests_remote;
#[cfg(test)]
mod tests_sandbox;
#[cfg(test)]
mod tests_train;
#[cfg(test)]
mod tests_validate;

/// Looks a teacher model up by its reference.
pub(crate) type Teachers = Arc<dyn Fn(&str) -> Result<teacher::TeacherInfo, String> + Send + Sync>;
