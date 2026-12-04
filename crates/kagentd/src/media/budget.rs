//! The media budgets (media.md section 8.3): what may be spent per day and month in each currency, enforced before a call is sent, on the
//! ledger in the usage store and the usage hub's clock.

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::model::{current_source, CallSource};
use kagent_core::session::SessionOrigin;
use kagent_providers::price::{format_micro, money};
use serde_json::{json, Value};

use super::estimate::Estimate;
use super::settings::Limits;
use super::Media;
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
}

impl Ticket {
    /// The call gave what it should: `charged` is what the provider said it charged, as `(micro-units, currency)`; else the estimate stands
    /// and is marked as one. Returns the sentence for the result: `charged 0.038 USD` or `estimated 0.04 USD`.
    pub fn settle(mut self, charged: Option<(i64, &str)>) -> Option<String> {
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

    fn drop_hold(&mut self) {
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

/// A session that nobody watches: a task, a subagent, a workflow run, an alert investigation, Telegram (media.md section 8.3).
pub fn unattended_origin(origin: SessionOrigin) -> bool {
    matches!(origin, SessionOrigin::Task | SessionOrigin::Subagent | SessionOrigin::Run | SessionOrigin::Alert | SessionOrigin::Telegram)
}

impl Media {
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
        let unattended = self.is_unattended(session).await;
        let meta = SpendMeta { kind: tool.into(), provider: provider.into(), model: model.into(), source: current_source().as_str().into(), session: session.into() };
        let ticket = |kind: Option<Kind>| Ticket { hub: self.usage.clone(), meta: meta.clone(), kind };
        let next_owner = "tell the owner; the budget is his to change in Settings -> Models -> Media. Do not try another model or a smaller call to get around it";
        match estimate {
            Estimate::Free => Ok(ticket(None)),
            Estimate::Unknown { .. } => {
                if unattended {
                    return Err(Refusal { what: format!("the price of {who} is not known, so an unattended call cannot be allowed"), next: "ask the owner to type its price in the model's dialog (Settings -> Models); do not retry".into() });
                }
                if self.any_budget() {
                    return Err(Refusal { what: format!("the price of {who} is not known, so the media budget cannot be kept"), next: "ask the owner to type its price in the model's dialog (Settings -> Models)".into() });
                }
                Ok(ticket(Some(Kind::Unpriced)))
            }
            Estimate::Priced { micro, currency, .. } => {
                let limits = self.limits_of(currency);
                if unattended && !limits.is_set() {
                    return Err(Refusal { what: format!("an unattended call may only spend inside a media budget, and none is set for {currency}"), next: "tell the owner (Settings -> Models -> Media); do not retry".into() });
                }
                match self.usage.counters.spend_reserve(self.usage.now_local(), currency, *micro, limits.day_micro(), limits.month_micro(), &meta) {
                    Ok(id) => Ok(ticket(Some(Kind::Held { id, currency: currency.clone(), estimate: *micro }))),
                    Err(over) => Err(Refusal { what: over_sentence(&over, currency, *micro), next: next_owner.into() }),
                }
            }
        }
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
