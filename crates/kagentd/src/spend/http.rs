//! `GET /api/usage/spend?from=YYYY-MM-DD&to=YYYY-MM-DD` (spend.md section 6, api.md section 11): the guard's caps and today's spend,
//! the cost of each day and of each conversation of the range, in the guard's currency, with the requests whose cost is unknown. Numbers,
//! names and conversation titles only: no prompt, no key. The caps are changed with `PUT /api/settings {spend: {...}}` (the owner's).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use crate::server::ApiResult;
use crate::AppState;

/// Micro-units as a number of the currency (two decimals are shown by the page).
fn units(micro: i64) -> f64 {
    micro as f64 / 1_000_000.0
}

#[derive(serde::Deserialize)]
pub struct SpendQuery {
    from: String,
    to: String,
}

pub async fn get(State(st): State<Arc<AppState>>, Query(q): Query<SpendQuery>) -> ApiResult<Response> {
    let (from, to) = crate::usage::report::range(&q.from, &q.to).map_err(crate::server::bad_request)?;
    let (from, to) = (from.format("%Y-%m-%d").to_string(), to.format("%Y-%m-%d").to_string());
    let section = st.settings.read().unwrap().spend_config();
    let currency = section.currency.clone();
    let counters = &st.usage.counters;
    let now = st.usage.now_local();
    let days: Vec<Value> = counters
        .spend_days(&from, &to, &currency)
        .into_iter()
        .map(|d| json!({"day": d.day, "cost": units(d.micro), "requests": d.requests, "estimated": d.estimated, "unpriced": d.unpriced}))
        .collect();
    let mut conversations = Vec::new();
    for c in counters.spend_conversations(&from, &to, &currency) {
        let title = st.agent.store().meta(&c.conversation).await.map(|m| m.title).unwrap_or_default();
        conversations.push(json!({"conversation": c.conversation, "title": title, "cost": units(c.micro), "requests": c.requests, "unpriced": c.unpriced}));
    }
    let body = json!({
        "from": from, "to": to, "currency": currency,
        "caps": {"askPerRequest": section.ask_per_request, "perConversationPerDay": section.per_conversation_per_day, "perDay": section.per_day},
        "today": units(counters.day_spent(now, &currency)),
        "days": days,
        "conversations": conversations,
    });
    Ok((StatusCode::OK, Json(body)).into_response())
}
