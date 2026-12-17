//! What the menu of the bot reads and changes (bots.md section 11): conversations, the model, alerts, the doctor and
//! tickets. The daemon's `DaemonAgent` answers from the real stores; the tests use a fake. It goes through the same
//! functions the screens use.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::Agent;
use serde_json::{json, Value};

use super::agent::DaemonAgent;
use crate::tickets::{By, Create, Filter, State};
use crate::watch::AlertStatus;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub id: String,
    pub title: String,
}

/// One chat model of an enabled provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRow {
    pub provider_id: String,
    pub provider: String,
    /// `<providerId>::<modelId>`.
    pub model_ref: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertRow {
    pub id: String,
    pub severity: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketRow {
    pub key: String,
    pub state: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorLine {
    /// `bad`, `warn` or `ok`.
    pub status: String,
    pub name: String,
    pub detail: String,
}

#[async_trait]
pub trait BotDesk: Send + Sync {
    /// The last `limit` conversations, newest first (not a worker's or a run's).
    async fn sessions(&self, limit: usize) -> Vec<SessionRow>;
    /// The model a conversation answers with (the default when it chose none).
    async fn current_model(&self, session: Option<&str>) -> String;
    fn models(&self) -> Vec<ModelRow>;
    /// The checks of `PUT /api/sessions/:id/model`; the reason when refused.
    async fn set_model(&self, session: &str, model_ref: &str) -> Result<(), String>;
    fn alerts(&self) -> Vec<AlertRow>;
    /// The starting message of a conversation about the alert, with its title.
    fn investigation(&self, alert: &str) -> Option<(String, String)>;
    async fn doctor(&self) -> (Option<u64>, Vec<DoctorLine>);
    /// Open tickets (not done, not dropped), newest first.
    fn tickets(&self) -> Vec<TicketRow>;
    /// A ticket in the Inbox, by the owner; its key.
    fn add_ticket(&self, title: &str) -> Result<String, String>;
}

fn ctx() -> kagent_core::tool::ToolContext {
    kagent_core::tool::ToolContext::standalone(Duration::from_secs(30), 24_000)
}

/// The doctor's score and its lines, `bad` first, then `warn`, then `ok`.
pub fn lines_of(checkup: &Value) -> (Option<u64>, Vec<DoctorLine>) {
    let score = checkup.get("score").and_then(Value::as_u64);
    let mut lines: Vec<DoctorLine> = checkup
        .get("checks")
        .and_then(Value::as_array)
        .map(|checks| {
            checks
                .iter()
                .map(|c| DoctorLine {
                    status: c["status"].as_str().unwrap_or("ok").to_string(),
                    name: c["name"].as_str().unwrap_or_default().to_string(),
                    detail: c["detail"].as_str().unwrap_or_default().to_string(),
                })
                .collect()
        })
        .unwrap_or_default();
    let rank = |s: &str| match s {
        "bad" => 0,
        "warn" => 1,
        _ => 2,
    };
    lines.sort_by_key(|l| rank(&l.status));
    (score, lines)
}

#[async_trait]
impl BotDesk for DaemonAgent {
    async fn sessions(&self, limit: usize) -> Vec<SessionRow> {
        let agent: &Arc<Agent> = &self.agent;
        // A conversation of a ruled project is not named on Telegram (routes.md section 12.12.5).
        agent.store().list().await.unwrap_or_default().into_iter().filter(|m| !self.project_withheld(m.project.as_deref())).take(limit).map(|m| SessionRow { id: m.id, title: m.title }).collect()
    }

    async fn current_model(&self, session: Option<&str>) -> String {
        let own = match session {
            Some(id) => self.agent.store().meta(id).await.ok().and_then(|m| m.model),
            None => None,
        };
        own.unwrap_or_else(|| self.settings.read().unwrap().chat_model.clone())
    }

    fn models(&self) -> Vec<ModelRow> {
        let names: std::collections::HashMap<String, String> = self.providers.providers().providers.values().map(|p| (p.id.clone(), p.name.clone())).collect();
        self.providers
            .enabled_models()
            .into_iter()
            .filter(|(_, m, _)| m.roles.iter().any(|r| r == "chat"))
            .map(|(pid, m, _)| ModelRow { provider: names.get(&pid).cloned().unwrap_or_else(|| pid.clone()), model_ref: format!("{pid}::{}", m.id), name: if m.name.is_empty() { m.id.clone() } else { m.name.clone() }, provider_id: pid })
            .collect()
    }

    async fn set_model(&self, session: &str, model_ref: &str) -> Result<(), String> {
        let default_model = self.settings.read().unwrap().chat_model.clone();
        crate::model_api::set(&self.agent, &self.providers, &default_model, session, &json!({"model": model_ref})).await.map(|_| ()).map_err(|e| e.2)
    }

    fn alerts(&self) -> Vec<AlertRow> {
        self.alerts.list(true, 50).into_iter().filter(|a| a.status == AlertStatus::Open).map(|a| AlertRow { id: a.id, severity: format!("{:?}", a.severity).to_lowercase(), title: a.title }).collect()
    }

    fn investigation(&self, alert: &str) -> Option<(String, String)> {
        let a = self.alerts.get(alert)?;
        Some((format!("Alert: {}", a.title), crate::watch::investigation_prompt(&a)))
    }

    async fn doctor(&self) -> (Option<u64>, Vec<DoctorLine>) {
        lines_of(&kagent_core::tools::timeline::checkup(&ctx()).await)
    }

    fn tickets(&self) -> Vec<TicketRow> {
        let mut open: Vec<_> = self.tickets.list(&Filter::default()).tickets.into_iter().filter(|t| !matches!(t.state, State::Done | State::Dropped) && !self.project_withheld(t.project.as_deref())).collect();
        open.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        open.into_iter().map(|t| TicketRow { key: t.key, state: t.state.word().to_string(), title: t.title }).collect()
    }

    fn add_ticket(&self, title: &str) -> Result<String, String> {
        let input = Create { title: title.to_string(), ..Default::default() };
        self.tickets.create(input, By::Owner).map(|t| t.key).map_err(|e| e.message().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_doctor_shows_what_is_wrong_first() {
        let (score, lines) = lines_of(&json!({"score": 88, "checks": [
            {"name": "swap in use", "status": "ok", "detail": "0%"},
            {"name": "disk /", "status": "warn", "detail": "88% used"},
            {"name": "hottest sensor", "status": "bad", "detail": "93 C"},
        ]}));
        assert_eq!(score, Some(88));
        assert_eq!(lines.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["hottest sensor", "disk /", "swap in use"]);
        assert_eq!(lines_of(&json!({})), (None, vec![]));
    }
}
