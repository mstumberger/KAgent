//! What the owner's clicks do to a run (training.md section 3): start, pause, resume, cancel, remove. A run is started here and
//! nowhere else: no tool calls these.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use kagent_core::audit::remote;

use super::types::{BudgetConfig, Pause, RunConfig, RunState, Stage, State};
use super::{Live, Training};
use crate::local_models::pull::{Outcome, Refusal};

impl Training {
    /// Claim the one slot for `id`, or say which run holds it.
    fn claim(&self, id: &str) -> Outcome<Arc<Live>> {
        let mut slot = self.live.lock().unwrap();
        if let Some(l) = slot.as_ref() {
            return Err(Refusal::Conflict(format!("the run {} is going: one run at a time (pause or cancel it first)", l.id)));
        }
        // Asked under the lock `stop_started_by` takes.
        let by = remote::current();
        if remote::is_out(&by) {
            return Err(Refusal::Conflict(remote::REVOKED.into()));
        }
        let live = Arc::new(Live { id: id.to_string(), halt: Default::default(), kill: Default::default(), why: Default::default(), cancelled: Default::default(), by });
        *slot = Some(live.clone());
        Ok(live)
    }

    pub(crate) fn release(&self, id: &str) {
        let mut slot = self.live.lock().unwrap();
        if slot.as_ref().is_some_and(|l| l.id == id) {
            *slot = None;
        }
    }

    /// `POST /api/training/runs`: the cheap checks, then the folder and the slot, then the scan of the code and the reading of the datasets
    /// off the async executor while the run is `preparing` (training.md section 18.3); a failure there ends the run with its refusal.
    pub fn start(self: &Arc<Self>, mut config: RunConfig) -> Outcome<State> {
        config.validate().map_err(Refusal::Invalid)?;
        if super::taxonomy::shipped(&config.language).is_none() {
            return Err(Refusal::Invalid(format!("no taxonomy for {}", config.language)));
        }
        // The trainer's base models and the trained model live in the models folder: no run starts while it is not available.
        self.host.models_root().map_err(Refusal::Conflict)?;
        let info = (self.teachers)(&config.teacher).map_err(|e| Refusal::Invalid(format!("the teacher cannot be used: {e}")))?;
        super::budget::check_config(&config.budget, &info.pricing).map_err(Refusal::Invalid)?;
        if let Some(id) = self.live_id() {
            return Err(Refusal::Conflict(format!("the run {id} is going: one run at a time (pause or cancel it first)")));
        }
        self.check_code(&mut config, &info)?;
        self.datasets_known(&config)?;
        let mut state = self.store.create(&config).map_err(|e| Refusal::Upstream(format!("the run's folder could not be made ({e})")))?;
        let live = match self.claim(&state.id) {
            Ok(l) => l,
            Err(e) => {
                let _ = self.store.remove(&state.id);
                return Err(e);
            }
        };
        state.state = RunState::Preparing;
        let _ = self.store.save(&state);
        self.states.lock().unwrap().insert(state.id.clone(), state.clone());
        let (me, id) = (self.clone(), state.id.clone());
        tokio::spawn(async move {
            let (hub, run) = (me.clone(), id.clone());
            let prepared = tokio::task::spawn_blocking(move || hub.prepare_sources(&run, &config, &info)).await.unwrap_or_else(|_| Err("the preparation of the sources stopped".into()));
            match prepared {
                Ok(()) => {
                    me.update(&id, |s| s.state = RunState::Generating);
                    super::driver::drive(me.clone(), live, id.clone()).await;
                }
                Err(why) => {
                    me.store.log(&id, &format!("the run was not started: {why}"));
                    let cancelled = live.cancelled.load(Ordering::SeqCst);
                    me.update(&id, |s| {
                        s.state = if cancelled { RunState::Cancelled } else { RunState::Failed };
                        s.stage = None;
                        s.error = Some(why);
                    });
                }
            }
            me.release(&id);
        });
        Ok(state)
    }

    /// The part of Start that reads files: the scan of the code, the datasets read and hashed again, `code.jsonl` and `sources.json`.
    fn prepare_sources(&self, id: &str, config: &RunConfig, info: &super::teacher::TeacherInfo) -> Result<(), String> {
        let code = self.scan_code(config, info)?;
        let datasets = self.prepare_datasets(config).map_err(|r| match r {
            Refusal::Invalid(m) | Refusal::Conflict(m) | Refusal::Missing(m) | Refusal::Upstream(m) => m,
        })?;
        self.write_sources(id, &code, &datasets).map_err(|e| format!("the run's sources could not be written ({e})"))
    }

    /// `code.jsonl` and `sources.json` of a new run (training.md section 18.2).
    fn write_sources(&self, id: &str, code: &super::cells::Prepared, datasets: &[serde_json::Value]) -> std::io::Result<()> {
        if !code.excerpts.is_empty() {
            self.store.rewrite(id, "code.jsonl", &code.excerpts)?;
            // The owner's code: readable by the owner only.
            std::fs::set_permissions(self.store.file(id, "code.jsonl"), <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o600))?;
        }
        let sources = serde_json::json!({"code": code.entries, "datasets": datasets});
        super::store::write_atomic(&self.store.file(id, "sources.json"), &serde_json::to_string_pretty(&sources).unwrap_or_default())
    }

    fn spawn(self: &Arc<Self>, live: Arc<Live>, id: String) {
        let me = self.clone();
        tokio::spawn(async move {
            super::driver::drive(me.clone(), live, id.clone()).await;
            me.release(&id);
        });
    }

    /// `POST /runs/<id>/pause`: stop starting work; the run is paused (kind `owner`) once what is in flight has ended.
    pub fn pause(&self, id: &str) -> Outcome<()> {
        let live = self.live.lock().unwrap().clone().filter(|l| l.id == id).ok_or_else(|| Refusal::Conflict("this run is not going".into()))?;
        *live.why.lock().unwrap() = Some(Pause::new("owner", "paused by you"));
        live.halt.cancel();
        Ok(())
    }

    /// `POST /runs/<id>/resume {budget?}`: a paused run (not one that continues by itself) or a failed one, on the owner's click.
    pub fn resume(self: &Arc<Self>, id: &str, budget: Option<BudgetConfig>) -> Outcome<State> {
        let s = self.state(id).ok_or_else(|| Refusal::Missing(format!("no run {id}")))?;
        match (s.state, s.pause.as_ref()) {
            (RunState::Paused, Some(p)) if p.is_automatic() && self.live_id().as_deref() == Some(id) => return Err(Refusal::Conflict("this run continues by itself when the night starts or the card is free".into())),
            (RunState::Paused | RunState::Failed, _) => {}
            _ => return Err(Refusal::Conflict(format!("a run that is {} cannot be resumed", serde_json::to_value(s.state).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()))),
        }
        if let Some(b) = budget {
            let config_now = self.store.config(id).ok_or_else(|| Refusal::Missing("the run has no config".into()))?;
            let info = (self.teachers)(&config_now.teacher).map_err(|e| Refusal::Invalid(format!("the teacher cannot be used: {e}")))?;
            super::budget::check_config(&b, &info.pricing).map_err(Refusal::Invalid)?;
            let mut config = self.store.config(id).ok_or_else(|| Refusal::Missing("the run has no config".into()))?;
            config.budget = b;
            config.validate().map_err(Refusal::Invalid)?;
            super::store::write_atomic(&self.store.file(id, "config.json"), &serde_json::to_string_pretty(&config).unwrap_or_default()).map_err(|e| Refusal::Upstream(e.to_string()))?;
        }
        let config = self.store.config(id).ok_or_else(|| Refusal::Missing("the run has no config".into()))?;
        if (!config.code.is_empty() || !config.datasets.is_empty()) && !self.store.file(id, "sources.json").exists() {
            return Err(Refusal::Conflict("this run's sources were never prepared: start a new run".into()));
        }
        let live = self.claim(id)?;
        let stage = s.stage.unwrap_or(Stage::Generating);
        let state = self.update(id, |s| {
            s.state = stage.state();
            s.pause = None;
            s.error = None;
        });
        self.spawn(live, id.to_string());
        state.ok_or_else(|| Refusal::Missing(format!("no run {id}")))
    }

    /// `POST /runs/<id>/cancel`: stop what runs (the process groups too), keep the files, the state is `cancelled`.
    pub fn cancel(&self, id: &str) -> Outcome<()> {
        let s = self.state(id).ok_or_else(|| Refusal::Missing(format!("no run {id}")))?;
        let live = self.live.lock().unwrap().clone().filter(|l| l.id == id);
        if let Some(live) = live {
            live.cancelled.store(true, Ordering::SeqCst);
            live.halt.cancel();
            live.kill.cancel();
            return Ok(());
        }
        if s.state.is_over() {
            return Err(Refusal::Conflict("this run is already over".into()));
        }
        self.update(id, |s| {
            s.state = RunState::Cancelled;
            s.pause = None;
        });
        Ok(())
    }

    /// Cancel the run that is going when a device `pick` names started it (remote.md section 10.2). How many: none or one.
    pub fn stop_started_by(&self, pick: remote::Pick<'_>) -> usize {
        let live = self.live.lock().unwrap().clone().filter(|l| pick(l.by.as_ref()) && !l.cancelled.load(Ordering::SeqCst));
        let Some(live) = live else { return 0 };
        self.store.log(&live.id, &format!("cancelled: {}", remote::REVOKED));
        usize::from(self.cancel(&live.id).is_ok())
    }

    /// The model ref of a run's model, when the run offers it: registered with the local runtime and better than its base.
    pub fn offered_ref(&self, id: &str) -> Outcome<(String, String)> {
        let s = self.state(id).ok_or_else(|| Refusal::Missing(format!("no run {id}")))?;
        let m = s.model.ok_or_else(|| Refusal::Conflict("this run made no model".into()))?;
        if !m.offered {
            return Err(Refusal::Conflict(format!("this model is not offered: {}", m.reasons.join("; "))));
        }
        let name = m.ollama_name.ok_or_else(|| Refusal::Conflict("this model is not registered with the local runtime".into()))?;
        let model_ref = self.host.ref_of(&name).ok_or_else(|| Refusal::Conflict(format!("the providers do not list {name}")))?;
        Ok((name, model_ref))
    }

    /// `DELETE /runs/<id>`: the folder of a run that is not going.
    pub fn remove(&self, id: &str) -> Outcome<()> {
        let s = self.state(id).ok_or_else(|| Refusal::Missing(format!("no run {id}")))?;
        if s.state.is_live() || self.live_id().as_deref() == Some(id) {
            return Err(Refusal::Conflict("this run is going: cancel it first".into()));
        }
        self.store.remove(id).map_err(|e| Refusal::Upstream(format!("the folder could not be removed ({e})")))?;
        self.states.lock().unwrap().remove(id);
        Ok(())
    }
}
