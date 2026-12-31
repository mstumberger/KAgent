//! Which model may read a repository in a deep audit (security-checks.md section 21.2, rule A3; security work). `may_read` is the one
//! place that decides it, from the provider's own local fact and the owner's switch of this very target; it is asked before a run and
//! again before every request.

use std::sync::Arc;

use kagent_core::agent::spend::Spend;
use kagent_core::model::ModelClient;
use kagent_providers::store::ResolvedModel;
use kagent_providers::{is_local, ProviderStore};

use super::deep_ask::Limits;
use super::settings::Target;
use super::{Refusal, SecCheck};

pub const NO_MODEL: &str = "No model on this computer can read this code. Add a local model, or allow a cloud model for this repository.";

/// What the daemon lends the audit once its model client exists.
pub struct Brain {
    pub client: Arc<dyn ModelClient>,
    pub providers: Arc<ProviderStore>,
    pub spend: Arc<dyn Spend>,
    pub limits: Limits,
}

/// The model of a run: one entry, kept for the whole run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reader {
    pub model_ref: String,
    pub name: String,
    pub local: bool,
    /// Tokens of its context window.
    pub window: u64,
}

/// A provider on this machine or network, and not a model that Ollama passes on to its cloud. By the model's name: that it is passed on
/// stands only in Ollama's own files (`remote_host`), which are not here when the Ollama is on another machine.
pub(super) fn stays_here(r: &ResolvedModel) -> bool {
    let id = r.model.id.to_ascii_lowercase();
    is_local(&r.provider) && !id.ends_with("-cloud") && !id.ends_with(":cloud")
}

/// Rule A3. Without `cloud` every entry of `model_ref` must be local; one that does not resolve is not.
pub fn may_read(providers: &ProviderStore, cloud: bool, folder: &str, model_ref: &str) -> Option<Reader> {
    let entries = providers.route_entries(model_ref).ok()?.unwrap_or_else(|| vec![model_ref.to_string()]);
    if !cloud && !entries.iter().all(|e| providers.resolve(e).is_ok_and(|r| stays_here(&r))) {
        return None;
    }
    entries.iter().find_map(|entry| {
        let r = providers.usable(entry).filter(|r| providers.refusal_of(folder, r).is_none())?;
        let model = if r.model.name.trim().is_empty() { &r.model.id } else { &r.model.name };
        Some(Reader { model_ref: entry.clone(), name: format!("{model} ({})", r.provider.name), local: stays_here(&r), window: r.config.context_window })
    })
}

impl SecCheck {
    /// Set once at start; until then no audit starts.
    pub fn set_brain(&self, brain: Brain) {
        let _ = self.deep.brain.set(brain);
    }

    /// The switch of this target as it counts now: false when the target is gone or the section was changed outside KAgent.
    pub(super) fn cloud_allowed(&self, target: &str) -> bool {
        self.config().target(target).is_some_and(|t| t.cloud_code)
    }

    /// The model a deep audit of `target` would use now.
    pub fn deep_reader(&self, target: &Target) -> Result<Reader, Refusal> {
        self.reader_if(target, self.cloud_allowed(&target.id))
    }

    /// The same if the switch were at `cloud`, for the question the page asks: the owner's own choices first, then any local one.
    pub(super) fn reader_if(&self, target: &Target, cloud: bool) -> Result<Reader, Refusal> {
        let none = || Refusal::new("no_model", NO_MODEL);
        let brain = self.deep.brain.get().ok_or_else(none)?;
        let chosen = {
            let s = self.deps.settings.read().unwrap();
            [s.chat_model.clone(), s.fast_model.clone(), s.fallback_model.clone()]
        };
        let read = |r: &str, cloud| may_read(&brain.providers, cloud, &target.value, r);
        chosen
            .iter()
            .filter(|r| !r.is_empty())
            .find_map(|r| read(r, cloud))
            // Nobody chose these, so only a local one is taken.
            .or_else(|| brain.providers.enabled_models().iter().find_map(|(provider, model, _)| read(&format!("{provider}::{}", model.id), false)))
            .ok_or_else(none)
    }

    /// Whether the model of a run may still read the code: before every request.
    pub(super) fn still_may_read(&self, target: &Target, reader: &Reader) -> bool {
        let Some(brain) = self.deep.brain.get() else { return false };
        let config = self.config();
        let listed = config.target(&target.id).is_some_and(|t| t.value == target.value);
        config.enabled && listed && may_read(&brain.providers, self.cloud_allowed(&target.id), &target.value, &reader.model_ref).is_some()
    }
}
