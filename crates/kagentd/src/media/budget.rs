//! The media budgets (media.md section 8.3): what may be spent per day and month in each currency, enforced before a call is sent, on the
//! ledger in the usage store and the usage hub's clock.

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::model::{current_source, CallSource};
use kagent_core::protocol::AgentEvent;
use kagent_core::session::SessionOrigin;
use kagent_providers::price::{format_micro, money};
use serde_json::{json, Value};

use super::estimate::Estimate;
use super::settings::Limits;
use super::Media;
use crate::media::jobs::Record;
use crate::usage::media_spend::{Over, SpendMeta, Spent, Which};
use crate::server::ApiResult;
use crate::usage::UsageHub;
use crate::AppState;

/// A call that is not sent, in the two halves of `ToolOutput::not_done`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub what: String,
    pub next: String,
}

impl Refusal {
    pub fn output(&self) -> kagent_core::tool::ToolOutput {
        kagent_core::tool::ToolOutput::not_done(&self.what, &self.next)
    }
}

/// A conversation limit that stopped a call (media.md section 8.8).
enum Stop {
    Count { limit: u32, made: u32 },
    Cost(Over),
}

enum Kind {
    Held { id: i64, currency: String, estimate: i64 },
    Unpriced,
}

/// What a call holds while it runs. `settle` after a success, `release` after an error; a ticket dropped with neither (the future was
/// stopped) releases.
pub struct Ticket {
    hub: Arc<UsageHub>,
    meta: SpendMeta,
    kind: Option<Kind>,
    /// The row of `media_made` this call holds until it is settled.
    made: Option<i64>,
}

impl Ticket {
    /// The call gave what it should: `charged` is what the provider said it charged, as `(micro-units, currency)`; else the estimate stands
    /// and is marked as one. Returns the sentence for the result: `charged 0.038 USD` or `estimated 0.04 USD`.
    pub fn settle(mut self, charged: Option<(i64, &str)>) -> Option<String> {
        self.made = None;
        match self.kind.take()? {
            Kind::Unpriced => {
                self.hub.counters.spend_unpriced(self.hub.now_local(), &self.meta);
                None
            }
            Kind::Held { id, currency, estimate } => match charged.filter(|(_, c)| *c == currency) {
                Some((micro, _)) => {
                    self.hub.counters.spend_settle(id, micro, false);
                    Some(format!("charged {}", money(micro, &currency)))
                }
                None => {
                    self.hub.counters.spend_settle(id, estimate, true);
                    Some(format!("estimated {}", money(estimate, &currency)))
                }
            },
        }
    }

    pub fn release(mut self) {
        self.drop_hold();
    }

    /// The hold handed over to a media job (media.md section 9.2), which settles or releases it by its ids after the tool call returned.
    /// Nothing is released when the ticket goes.
    pub fn detach(mut self) -> Hold {
        let made = self.made.take();
        match self.kind.take() {
            Some(Kind::Held { id, currency, estimate }) => Hold { spend_id: Some(id), made_id: made, micro: estimate, currency, unpriced: false },
            Some(Kind::Unpriced) => Hold { spend_id: None, made_id: made, micro: 0, currency: String::new(), unpriced: true },
            None => Hold { spend_id: None, made_id: made, micro: 0, currency: String::new(), unpriced: false },
        }
    }

    fn drop_hold(&mut self) {
        if let Some(id) = self.made.take() {
            self.hub.counters.made_release(id);
        }
        if let Some(Kind::Held { id, .. }) = self.kind.take() {
            self.hub.counters.spend_release(id);
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.drop_hold();
    }
}

/// What a ticket held, by the ids of its ledger rows: kept in a media job's row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    pub spend_id: Option<i64>,
    pub made_id: Option<i64>,
    pub micro: i64,
    pub currency: String,
    /// A call with no known price on a setup with no budget: an unpriced row is written when it is settled.
    pub unpriced: bool,
}

/// A session that nobody watches: a task, a subagent, a workflow run, an alert investigation, Telegram, a mailbox watch (media.md section 8.3).
pub fn unattended_origin(origin: SessionOrigin) -> bool {
    matches!(origin, SessionOrigin::Task | SessionOrigin::Subagent | SessionOrigin::Run | SessionOrigin::Alert | SessionOrigin::Telegram | SessionOrigin::Mail)
}

/// Why no paid media job starts here (review 2, SH4; review 4, S3).
pub enum NoJob {
    /// A place nobody watches: `a task or schedule`, `a subagent`, `a workflow`, `an outside agent`.
    From(&'static str),
    /// The conversation's record could not be read.
    Unreadable,
}

impl Media {
    /// Why the conversation's project may not send to the media `provider`'s `model` (a speech provider is `voice:<id>`).
    async fn rule_refusal(&self, tool: &str, session: &str, provider: &str, model: &str) -> Option<String> {
        use crate::project_rules::outside;
        let project = match outside::session_project(&self.sessions, session).await {
            Ok(project) => project?,
            Err(()) => return outside::untold(&self.settings, "not sent"),
        };
        match provider.strip_prefix("voice:") {
            Some(id) => {
                let kind = if tool == "transcribe" { kagent_providers::voice::Kind::Stt } else { kagent_providers::voice::Kind::Tts };
                outside::speech_refusal(&self.settings, &self.providers, &project, id, kind, "not sent")
            }
            None => outside::model_refusal(&self.providers, &project, &format!("{provider}::{model}")),
        }
    }

    /// Where nobody answers a paid media job's card (review 2, SH4; media.md section 9.3): a task, a subagent, a workflow, an outside
    /// agent. The same places the agent refuses an `attended_only` call from before any card, checked again when the job starts, so a
    /// path past the agent is refused too. Telegram is the owner writing: not one of them.
    pub async fn nobody_answers(&self, session: &str) -> Option<NoJob> {
        match current_source() {
            CallSource::Task => return Some(NoJob::From("a task or schedule")),
            CallSource::Subagent => return Some(NoJob::From("a subagent")),
            _ => {}
        }
        if session.starts_with("agent:") {
            return Some(NoJob::From("an outside agent"));
        }
        // A conversation whose record cannot be read gets no paid job (fail closed, review 3), with its own sentence (review 4, S3).
        match crate::media::jobs::record(&self.sessions, session).await {
            Record::Here(origin) => kagent_core::permission::root::unattended_session(origin).filter(|p| *p != "Telegram").map(NoJob::From),
            Record::Gone => Some(NoJob::Unreadable),
            Record::Unreadable(why) => {
                tracing::warn!("media jobs: the record of conversation {session} could not be read: {why}");
                Some(NoJob::Unreadable)
            }
        }
    }

    async fn is_unattended(&self, session: &str) -> bool {
        if matches!(current_source(), CallSource::Task | CallSource::Subagent) {
            return true;
        }
        self.sessions.meta(session).await.is_ok_and(|m| unattended_origin(m.origin))
    }

    fn limits_of(&self, currency: &str) -> Limits {
        self.settings.read().unwrap().media_config().budgets.get(currency).cloned().unwrap_or_default()
    }

    fn any_budget(&self) -> bool {
        self.settings.read().unwrap().media_config().budgets.values().any(Limits::is_set)
    }

    /// Whether the call may be sent, and the hold it keeps while it runs. `who` is `"flux (Pictures)"`: the model in the sentences.
    pub async fn authorize(&self, tool: &str, estimate: &Estimate, session: &str, provider: &str, model: &str, who: &str) -> Result<Ticket, Refusal> {
        // The conversation's project rule decides the media model before anything is counted or spent (routes.md section 12.12.3).
        if let Some(what) = self.rule_refusal(tool, session, provider, model).await {
            return Err(Refusal { what, next: "tell the owner: the project's rule is his to change in Settings -> Projects, or he picks an allowed model in Settings -> Models -> Media and recipes. Do not try another model to get around it".into() });
        }
        // A paid media job asks the owner on a card every time and is refused before any card where nobody answers (`nobody_answers`):
        // where it gets here, an approved card was the owner's answer, Telegram included, so it needs no media budget (review 3, S4).
        // Only from a conversation the owner is at: a chat, a voice conversation or Telegram; an alert keeps the budget rule (review 3,
        // S4; review 4, S2).
        let job = matches!(tool, "create_video" | "create_music");
        let attended_job = job
            && matches!(crate::media::jobs::record(&self.sessions, session).await, Record::Here(SessionOrigin::Chat | SessionOrigin::Voice | SessionOrigin::Telegram));
        let unattended = !attended_job && self.is_unattended(session).await;
        let meta = SpendMeta { kind: tool.into(), provider: provider.into(), model: model.into(), source: current_source().as_str().into(), session: session.into() };
        // The calls of this conversation (media.md section 8.8): counted first; the row goes again when the money is refused.
        let counted = matches!(tool, "create_image" | "create_audio" | "create_video" | "create_music");
        let max = self.settings.read().unwrap().media_config().max_per_conversation;
        let made = if counted {
            match self.usage.counters.made_reserve(self.usage.now_local(), max, &meta) {
                Ok(id) => Some(id),
                Err((limit, made)) => return Err(self.stopped(session, Stop::Count { limit, made }, "", 0)),
            }
        } else {
            None
        };
        // Dropped on every refusal below, so the count of this call goes again.
        let mut hold = Ticket { hub: self.usage.clone(), meta: meta.clone(), kind: None, made };
        let next_owner = "tell the owner; the budget is his to change in Settings -> Models -> Media and recipes. Do not try another model or a smaller call to get around it";
        match estimate {
            Estimate::Free => Ok(hold),
            Estimate::Unknown { .. } => {
                if unattended {
                    return Err(Refusal { what: format!("the price of {who} is not known, so an unattended call cannot be allowed"), next: "ask the owner to type its price in the model's dialog (Settings -> Models); do not retry".into() });
                }
                if self.any_budget() {
                    return Err(Refusal { what: format!("the price of {who} is not known, so the media budget cannot be kept"), next: "ask the owner to type its price in the model's dialog (Settings -> Models)".into() });
                }
                hold.kind = Some(Kind::Unpriced);
                Ok(hold)
            }
            Estimate::Priced { micro, currency, .. } => {
                let limits = self.limits_of(currency);
                if unattended && !limits.is_set() {
                    return Err(Refusal { what: format!("an unattended call may only spend inside a media budget, and none is set for {currency}"), next: "tell the owner (Settings -> Models -> Media and recipes); do not retry".into() });
                }
                match self.usage.counters.spend_reserve(self.usage.now_local(), currency, *micro, limits.day_micro(), limits.month_micro(), limits.conversation_micro(), &meta) {
                    Ok(id) => {
                        hold.kind = Some(Kind::Held { id, currency: currency.clone(), estimate: *micro });
                        Ok(hold)
                    }
                    Err(over) if over.which == Which::Conversation => Err(self.stopped(session, Stop::Cost(over), currency, *micro)),
                    Err(over) => Err(Refusal { what: over_sentence(&over, currency, *micro), next: next_owner.into() }),
                }
            }
        }
    }

    /// A conversation limit stopped the call: the refusal, and one toast for the owner per conversation and limit (media.md section 8.8).
    fn stopped(&self, session: &str, stop: Stop, currency: &str, micro: i64) -> Refusal {
        let (what, which) = match &stop {
            Stop::Count { limit, made } => (format!("this conversation has made {made} pictures and sounds, which is the limit of {limit} the owner set"), "count"),
            Stop::Cost(o) => {
                let est = if o.estimated > 0 { format!(" ({} of it estimated)", money(o.estimated, currency)) } else { String::new() };
                (format!("the media budget of {} for this conversation would be passed: {} is spent in it{est}, {} is left and this call is estimated at {}", money(o.limit, currency), money(o.spent, currency), money((o.limit - o.spent).max(0), currency), money(micro, currency)), "cost")
            }
        };
        if let Some(tx) = self.events.get() {
            let text = format!("Media limit of this conversation reached: {what}. Raise it in Settings -> Models -> Media and recipes.");
            if let AgentEvent::Notice { level, text, key, kind, action, actions, ms, .. } = AgentEvent::keyed_notice("warn", text, format!("media:conversation:{session}:{which}")) {
                let _ = tx.send(AgentEvent::Notice { level, text, key, session_id: Some(session.to_string()), kind, action, actions, ms });
            }
        }
        Refusal { what, next: "tell the owner; the limit is his to change in Settings -> Models -> Media and recipes. Do not try another model, a smaller call or a new conversation to get around it".into() }
    }

    /// The line the card shows under the estimate: `Budget left: 1.92 USD today, 17.92 USD this month`; none when no budget is set for it.
    pub fn budget_left_line(&self, currency: &str) -> Option<String> {
        let limits = self.limits_of(currency);
        let (day, month) = self.usage.counters.spend_totals(self.usage.now_local(), currency);
        let left = |limit: Option<i64>, spent: Spent, window: &str| limit.map(|l| format!("{} {window}", money((l - spent.micro).max(0), currency)));
        let parts: Vec<String> = [left(limits.day_micro(), day, "today"), left(limits.month_micro(), month, "this month")].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| format!("Budget left: {}", parts.join(", ")))
    }

    /// `GET /api/media/budget` (api.md): every budget with what is spent and left, and the currencies that spent with no budget.
    pub fn budget_view(&self) -> Value {
        let at = self.usage.now_local();
        let budgets = self.settings.read().unwrap().media_config().budgets;
        let mut currencies: Vec<String> = budgets.keys().cloned().collect();
        for c in self.usage.counters.spend_currencies(at) {
            if !currencies.contains(&c) {
                currencies.push(c);
            }
        }
        currencies.sort();
        let rows: Vec<Value> = currencies
            .iter()
            .map(|currency| {
                let limits = budgets.get(currency).cloned().unwrap_or_default();
                let (day, month) = self.usage.counters.spend_totals(at, currency);
                let one = |limit: Option<i64>, spent: Spent| {
                    limit.map(|l| json!({"limit": format_micro(l), "spent": format_micro(spent.micro), "left": format_micro((l - spent.micro).max(0)), "estimated": format_micro(spent.estimated), "over": spent.micro > l}))
                };
                json!({"currency": currency, "day": one(limits.day_micro(), day), "month": one(limits.month_micro(), month),
                       "spentToday": format_micro(day.micro), "spentMonth": format_micro(month.micro)})
            })
            .collect();
        let (ud, um) = self.usage.counters.spend_unpriced_counts(at);
        json!({"budgets": rows, "unpriced": {"today": ud, "month": um}, "day": at.format("%Y-%m-%d").to_string(), "month": at.format("%Y-%m").to_string()})
    }
}

/// `the daily media budget of 2.00 USD would be passed: 1.90 USD is spent today (0.30 USD of it estimated), 0.10 USD is left and this call is
/// estimated at 0.20 USD`.
fn over_sentence(o: &Over, currency: &str, micro: i64) -> String {
    let (name, when) = match o.which {
        Which::Day => ("daily", "today"),
        Which::Month => ("monthly", "this month"),
        Which::Conversation => ("conversation", "in this conversation"),
    };
    let est = if o.estimated > 0 { format!(" ({} of it estimated)", money(o.estimated, currency)) } else { String::new() };
    format!(
        "the {name} media budget of {} would be passed: {} is spent {when}{est}, {} is left and this call is estimated at {}",
        money(o.limit, currency),
        money(o.spent, currency),
        money((o.limit - o.spent).max(0), currency),
        money(micro, currency)
    )
}

/// `GET /api/media/budget` (api.md): every budget with what is spent and left.
pub async fn get_budget(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(st.media.budget_view()).into_response())
}
