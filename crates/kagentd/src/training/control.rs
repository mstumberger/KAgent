//! What the owner's clicks do to a run (training.md section 3): start, pause, resume, cancel, remove. A run is started here and
//! nowhere else: no tool calls these.

use std::sync::atomic::Ordering;
use std::sync::Arc;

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
        let live = Arc::new(Live { id: id.to_string(), halt: Default::default(), kill: Default::default(), why: Default::default(), cancelled: Default::default() });
        *slot = Some(live.clone());
        Ok(live)
    }

    pub(crate) fn release(&self, id: &str) {
        let mut slot = self.live.lock().unwrap();
        if slot.as_ref().is_some_and(|l| l.id == id) {
            *slot = None;
        }
    }

    /// `POST /api/training/runs`: check the config, make the folder, start the worker.
    pub fn start(self: &Arc<Self>, mut config: RunConfig) -> Outcome<State> {
        config.validate().map_err(Refusal::Invalid)?;
        if super::taxonomy::shipped(&config.language).is_none() {
            return Err(Refusal::Invalid(format!("no taxonomy for {}", config.language)));
        }
        let info = (self.teachers)(&config.teacher).map_err(|e| Refusal::Invalid(format!("the teacher cannot be used: {e}")))?;
        super::budget::check_config(&config.budget, &info.pricing).map_err(Refusal::Invalid)?;
        if let Some(id) = self.live_id() {
            return Err(Refusal::Conflict(format!("the run {id} is going: one run at a time (pause or cancel it first)")));
        }
        let code = self.prepare_code(&mut config, &info)?;
        let datasets = self.prepare_datasets(&config)?;
        let state = self.store.create(&config).map_err(|e| Refusal::Upstream(format!("the run's folder could not be made ({e})")))?;
        if let Err(e) = self.write_sources(&state.id, &code, &datasets) {
            let _ = self.store.remove(&state.id);
            return Err(Refusal::Upstream(format!("the run's sources could not be written ({e})")));
        }
        let live = match self.claim(&state.id) {
            Ok(l) => l,
            Err(e) => {
                let _ = self.store.remove(&state.id);
                return Err(e);
            }
        };
        self.states.lock().unwrap().insert(state.id.clone(), state.clone());
        self.spawn(live, state.id.clone());
        Ok(state)
    }

    /// `code.jsonl` and `sources.json` of a new run (training.md section 18.2).
    fn write_sources(&self, id: &str, code: &super::cells::Prepared, datasets: &[serde_json::Value]) -> std::io::Result<()> {
        if !code.excerpts.is_empty() {
            self.store.rewrite(id, "code.jsonl", &code.excerpts)?;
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
