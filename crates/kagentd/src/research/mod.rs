//! Deep research in the daemon (docs/specs/research.md sections 6 and 7, security work): the jobs, their limits and their place in the
//! conversation. The steps are `kagent_core::research`; the pages come from the one guarded fetch (`web.rs`).

pub mod api;
mod job;
pub mod settings;
pub mod store;
pub mod tool;
mod web;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use kagent_core::agent::spend::{Charge, Priced, Spend};
use kagent_core::agent::Agent;
use kagent_core::model::{current_source, CallSource, ModelClient};
use kagent_core::protocol::AgentEvent;
use kagent_core::research::sites::SiteRules;
use kagent_core::research::{Depth, Models, State, Stops};
use kagent_core::session::{SessionMeta, SessionOrigin};
use kagent_providers::store::ResolvedModel;
use kagent_providers::ProviderStore;
use tokio::sync::broadcast;

use crate::settings::Settings;
use store::{Record, Store};

/// The jobs, under `<data>`. Not `research`: that folder holds the tokens of the coding agents' research runs, which empty it at every start.
pub const FOLDER: &str = "deep-research";
pub const QUESTION_CHARS: usize = 1_000;
/// Researches at one time in the daemon.
const AT_ONCE: usize = 2;

pub type ResearchCell = Arc<OnceLock<Arc<Research>>>;
pub type Redact = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// What a start asks for.
#[derive(Debug, Clone, Default)]
pub struct Ask {
    pub question: String,
    pub depth: Option<Depth>,
    pub sites: Vec<String>,
    pub without: Vec<String>,
    /// Micro-units; none: the depth's own.
    pub max_cost: Option<i64>,
}

/// Why nothing was started, in words for the owner and the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoStart {
    /// The request itself is wrong.
    Bad(String),
    Gone,
    /// Not now, or not here.
    Conflict(String),
}

impl NoStart {
    pub fn text(&self) -> &str {
        match self {
            Self::Bad(why) | Self::Conflict(why) => why,
            Self::Gone => "the conversation is gone",
        }
    }
}

/// Where a call comes from (research.md section 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The owner can answer a card.
    Attended,
    Unattended,
    Never(&'static str),
}

/// A checked start.
#[derive(Debug, Clone)]
pub struct Plan {
    pub question: String,
    pub depth: Depth,
    pub rules: SiteRules,
    pub sites: Vec<String>,
    pub without: Vec<String>,
    pub max_cost: i64,
    pub currency: String,
    pub priced: bool,
    pub models: Models,
    pub project: Option<String>,
}

/// See `Research::offer`.
pub struct Offer {
    pub depth: Depth,
    pub currency: String,
    pub priced: bool,
    /// The conversation's model and the one that reads the pages.
    pub models: Result<(String, String), NoStart>,
}

pub struct Deps {
    pub agent: Arc<Agent>,
    pub web: Arc<crate::web::Web>,
    pub providers: Arc<ProviderStore>,
    pub settings: Arc<RwLock<Settings>>,
    pub model: Arc<dyn ModelClient>,
    pub spend: Arc<dyn Spend>,
    pub redact: Redact,
    pub events: broadcast::Sender<AgentEvent>,
    pub root: PathBuf,
}

struct Live {
    id: String,
    stops: Stops,
}

pub struct Research {
    deps: Deps,
    store: Store,
    live: Mutex<HashMap<String, Live>>,
}

/// The place of a running job; it is free again when this is dropped.
struct Slot {
    research: Arc<Research>,
    session: String,
    stops: Stops,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.research.live.lock().unwrap().remove(&self.session);
    }
}

fn conflict(why: impl Into<String>) -> NoStart {
    NoStart::Conflict(why.into())
}

impl Research {
    pub fn new(deps: Deps) -> Arc<Self> {
        Arc::new(Self { store: Store::new(deps.root.clone()), deps, live: Mutex::default() })
    }

    async fn meta(&self, session: &str) -> Result<SessionMeta, NoStart> {
        self.deps.agent.store().meta(session).await.map_err(|_| NoStart::Gone)
    }

    /// Who could answer a card for a call made now in `session`. A conversation whose record cannot be read is no place for one.
    pub async fn place(&self, session: &str) -> Place {
        if session.starts_with("agent:") {
            return Place::Never("an outside agent");
        }
        let Ok(meta) = self.meta(session).await else { return Place::Never("a conversation whose record cannot be read") };
        match meta.origin {
            SessionOrigin::Run => Place::Never("a workflow's own session"),
            SessionOrigin::Subagent => Place::Never("a subagent"),
            _ if meta.parent.is_some() || meta.coder.is_some() => Place::Never("a subagent"),
            SessionOrigin::Task | SessionOrigin::Alert | SessionOrigin::Telegram | SessionOrigin::Mail => Place::Unattended,
            SessionOrigin::Chat | SessionOrigin::Voice if matches!(current_source(), CallSource::Task | CallSource::Subagent) => Place::Unattended,
            SessionOrigin::Chat | SessionOrigin::Voice => Place::Attended,
        }
    }

    fn usable(&self, model_ref: &str, project: Option<&str>) -> Result<(String, ResolvedModel), NoStart> {
        const PICK: &str = "pick one in Settings -> Models -> Model settings";
        let r = self.deps.providers.usable(model_ref).ok_or_else(|| match self.deps.providers.unusable(model_ref) {
            Some(why) if !model_ref.is_empty() => conflict(format!("the model {model_ref} cannot be used ({why}): {PICK}")),
            _ => conflict(format!("no chat model is selected: {PICK}")),
        })?;
        let model = format!("{}::{}", r.account(), r.model.id);
        match project.and_then(|p| self.deps.providers.project_refusal(p, &model)) {
            Some(why) => Err(conflict(why)),
            None => Ok((model, r)),
        }
    }

    /// The conversation's model, and the worker model for the pages when the owner set one that may be used here.
    fn models(&self, meta: &SessionMeta) -> Result<Models, NoStart> {
        let (chat, worker) = {
            let s = self.deps.settings.read().unwrap();
            (meta.model.clone().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| s.chat_model.clone()), s.agents_config().worker_model)
        };
        let project = meta.project.as_deref();
        let (main, main_facts) = self.usable(&chat, project)?;
        let own = Some(worker).filter(|w| !w.is_empty()).and_then(|w| self.usable(&w, project).ok());
        let (reader, facts) = own.as_ref().map_or((&main, &main_facts), |(m, f)| (m, f));
        let thinks = |r: &ResolvedModel| !r.config.reasoning_levels.is_empty();
        // About three characters a token, less the instructions and the answer.
        let room = usize::try_from(facts.config.context_window).unwrap_or(usize::MAX).saturating_sub(4_096).max(1_024).saturating_mul(3);
        Ok(Models {
            at_once: if kagent_providers::is_local_url(&facts.provider.api.base_url) { 1 } else { 3 },
            page_chars: room,
            main_thinks: thinks(&main_facts),
            reader_thinks: thinks(facts),
            reader: reader.clone(),
            main: main.clone(),
        })
    }

    fn priced(&self, models: &Models) -> bool {
        [&models.main, &models.reader].iter().all(|m| !matches!(self.deps.spend.price(m), Priced::Unseen(_)))
    }

    /// What the sheet shows before a start: the models, whether their price is known, or why none can start.
    pub async fn offer(&self, session: &str) -> Result<Offer, NoStart> {
        let meta = self.meta(session).await?;
        let models = self.models(&meta);
        Ok(Offer {
            depth: self.deps.settings.read().unwrap().research_config().depth,
            currency: self.deps.spend.caps().currency,
            priced: models.as_ref().is_ok_and(|m| self.priced(m)),
            models: models.map(|m| (m.main, m.reader)),
        })
    }

    /// Everything a start needs, checked. `cap`: the owner's amount for work nobody watches.
    pub async fn plan(&self, session: &str, ask: &Ask, cap: Option<i64>) -> Result<Plan, NoStart> {
        let question = (self.deps.redact)(ask.question.trim());
        if question.is_empty() || ask.question.trim().chars().count() > QUESTION_CHARS {
            return Err(NoStart::Bad(format!("the question is 1 to {QUESTION_CHARS} characters")));
        }
        let rules = SiteRules::new(&ask.sites, &ask.without).map_err(NoStart::Bad)?;
        if ask.max_cost.is_some_and(|m| m <= 0) {
            return Err(NoStart::Bad("the most it may cost is above zero".into()));
        }
        let meta = self.meta(session).await?;
        if matches!(meta.origin, SessionOrigin::Subagent | SessionOrigin::Run) || meta.parent.is_some() || meta.coder.is_some() {
            return Err(conflict("a research belongs to a conversation, not to the session of a subagent, a run or a coding agent"));
        }
        if self.deps.web.search_config().chain().is_empty() {
            return Err(conflict("web search is off (Settings -> Web)"));
        }
        let models = self.models(&meta)?;
        let depth = if cap.is_some() { Depth::Quick } else { ask.depth.unwrap_or_else(|| self.deps.settings.read().unwrap().research_config().depth) };
        let max_cost = cap.or(ask.max_cost).unwrap_or(depth.limits().cost);
        let priced = self.priced(&models);
        if cap.is_some() {
            if !priced {
                return Err(conflict("the price of the model is not known, so research.unattendedCost cannot be kept"));
            }
            if self.deps.agent.conversation_rule(session).await.is_some() {
                return Err(conflict("the project of this conversation has a provider rule: only the owner starts a research here"));
            }
        }
        self.free(session)?;
        Ok(Plan { question, depth, rules, sites: ask.sites.clone(), without: ask.without.clone(), max_cost, currency: self.deps.spend.caps().currency, priced, models, project: meta.project })
    }

    fn free(&self, session: &str) -> Result<(), NoStart> {
        Self::room(&self.live.lock().unwrap(), session)
    }

    fn room(live: &HashMap<String, Live>, session: &str) -> Result<(), NoStart> {
        if live.contains_key(session) {
            return Err(conflict("a research of this conversation runs already"));
        }
        if live.len() >= AT_ONCE {
            return Err(conflict(format!("{AT_ONCE} researches run already: wait for one to end, or stop it")));
        }
        Ok(())
    }

    fn slot(self: &Arc<Self>, session: &str, id: &str) -> Result<Slot, NoStart> {
        let mut live = self.live.lock().unwrap();
        Self::room(&live, session)?;
        let stops = Stops::default();
        live.insert(session.into(), Live { id: id.into(), stops: stops.clone() });
        Ok(Slot { research: self.clone(), session: session.into(), stops })
    }

    /// The first Stop writes the report from what there is, the second ends it with none. False when it does not run.
    pub fn stop(&self, session: &str, id: &str) -> bool {
        let live = self.live.lock().unwrap();
        let Some(job) = live.get(session).filter(|j| j.id == id) else { return false };
        if job.stops.gather.is_cancelled() {
            job.stops.all.cancel();
        }
        job.stops.gather.cancel();
        true
    }

    /// The kill switch.
    pub fn stop_all(&self) {
        self.live.lock().unwrap().values().for_each(|j| j.stops.all.cancel());
    }

    /// The conversation is deleted: its research ends and its files go.
    pub fn forget(&self, session: &str) {
        if let Some(job) = self.live.lock().unwrap().get(session) {
            job.stops.all.cancel();
        }
        self.store.remove(session);
    }

    pub fn list(&self, session: &str) -> Vec<Record> {
        self.store.list(session)
    }

    pub fn get(&self, session: &str, id: &str) -> Option<Record> {
        self.store.load(session, id)
    }

    fn tell(&self, r: &Record) {
        let _ = self.deps.events.send(AgentEvent::ResearchUpdated { session_id: r.session.clone(), id: r.id.clone(), state: r.state, step: r.step, pages: r.pages, cost: cost_of(r) });
    }

    fn save(&self, r: &Record) {
        if let Err(e) = self.store.save(r) {
            tracing::warn!("research {}: not saved: {e}", r.id);
        }
    }
}

/// What it cost so far; unknown when a model has no price the guard can see.
pub fn cost_of(r: &Record) -> Charge {
    Charge { micro: r.priced.then_some(r.micro), currency: r.currency.clone(), estimated: true }
}

/// A job that ended with nothing running, as the owner sees its state.
fn ended(state: State) -> bool {
    state != State::Running
}

#[cfg(test)]
mod tests;
