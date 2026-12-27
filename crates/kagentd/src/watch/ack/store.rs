//! Acknowledging in the store (alerts.md section 1.1): only open alerts, only the ones that were shown, the audit record first.

use chrono::{DateTime, Utc};
use kagent_core::audit::AuditKind;
use kagent_core::protocol::AgentEvent;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::super::{Alert, AlertManager, AlertStatus, Severity};
use super::always_asks;
use crate::net::guard::clean::line;

/// Who acknowledged an alert: `owner` (the window), `telegram` (his button there) or `agent` (KAgent, asked in `session_id`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AckedBy {
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub at: DateTime<Utc>,
}

impl AckedBy {
    pub fn new(by: &str) -> Self {
        Self { by: by.into(), session_id: None, at: Utc::now() }
    }

    pub fn agent(session_id: &str) -> Self {
        Self { session_id: Some(session_id.into()), ..Self::new("agent") }
    }
}

/// An alert as the owner was shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub id: String,
    pub rule: String,
    pub severity: Severity,
    /// Cleaned to one line.
    pub title: String,
    pub count: u32,
    /// It always asks (`always_asks`).
    pub asks: bool,
}

impl Shown {
    pub fn of(a: &Alert) -> Self {
        Self { id: a.id.clone(), rule: line(&a.rule, 80), severity: a.severity, title: line(&a.title, 200), count: a.count, asks: always_asks(a) }
    }

    /// Nothing was named: the owner acts on the alert as it is now, whatever happens to it until then.
    pub(super) fn as_it_is(a: &Alert) -> Self {
        Self { severity: Severity::High, asks: true, count: u32::MAX, ..Self::of(a) }
    }

    /// Why the alert as it is now is not the one that was shown (rule 5); `None`: it may be acknowledged.
    fn changed(&self, now: &Alert) -> Option<&'static str> {
        if now.status != AlertStatus::Open {
            return Some("it is not open any more");
        }
        if now.severity > self.severity || (always_asks(now) && !self.asks) {
            return Some("its severity rose after the owner was asked");
        }
        (self.asks && now.count > self.count).then_some("it happened again after the owner was asked")
    }
}

/// The acknowledged alerts, and the ids of the others with the reason.
pub type Outcome = (Vec<Shown>, Vec<(String, String)>);

impl AlertManager {
    /// The owner's own acknowledge of one alert. `Ok(None)`: no such alert. One that is not open stays as it is.
    pub fn ack(&self, id: &str, note: Option<String>, by: AckedBy) -> anyhow::Result<Option<Alert>> {
        let Some(alert) = self.get(id) else { return Ok(None) };
        if alert.status == AlertStatus::Open {
            self.ack_shown(&[Shown::as_it_is(&alert)], note, by, "")?;
        }
        Ok(self.get(id))
    }

    /// Acknowledge the alerts of `shown` that are still what was shown. Returns the acknowledged ones, and the others with the reason.
    /// The audit record is written first: when it cannot be, nothing changes.
    pub fn ack_shown(&self, shown: &[Shown], note: Option<String>, by: AckedBy, call_id: &str) -> anyhow::Result<Outcome> {
        let session = by.session_id.clone().unwrap_or_else(|| "watch".into());
        self.ack_recorded(shown, note, by, call_id, |data| self.record(&session, data))
    }

    /// The audit record of an acknowledge.
    pub(super) fn record(&self, session: &str, data: serde_json::Value) -> anyhow::Result<()> {
        match &self.audit {
            Some(audit) => audit.append(AuditKind::Alert, session, data).map(|_| ()),
            None => Ok(()),
        }
    }

    pub(super) fn ack_recorded(&self, shown: &[Shown], note: Option<String>, by: AckedBy, call_id: &str, record: impl FnOnce(serde_json::Value) -> anyhow::Result<()>) -> anyhow::Result<Outcome> {
        let mut g = self.inner.lock().unwrap();
        let (mut done, mut left) = (Vec::new(), Vec::new());
        for s in shown {
            match g.alerts.iter().find(|a| a.id == s.id) {
                None => left.push((s.id.clone(), "it is not in the list any more".to_string())),
                Some(a) => match s.changed(a) {
                    Some(why) => left.push((s.id.clone(), why.to_string())),
                    None => done.push(Shown::of(a)),
                },
            }
        }
        if done.is_empty() {
            return Ok((done, left));
        }
        let alerts: Vec<_> = done.iter().map(|s| json!({"id": s.id, "rule": s.rule, "severity": s.severity, "title": s.title})).collect();
        record(json!({"action": "acknowledged", "by": by.by, "callId": call_id, "note": note, "alerts": alerts}))?;
        let mut changed = Vec::new();
        for a in g.alerts.iter_mut().filter(|a| done.iter().any(|s| s.id == a.id)) {
            a.status = AlertStatus::Acked;
            a.note = note.clone();
            a.acked_by = Some(by.clone());
            changed.push(a.clone());
        }
        let snapshot = g.alerts.clone();
        drop(g);
        self.save(&snapshot);
        for a in changed {
            let _ = self.events.send(AgentEvent::AlertUpdated { alert: serde_json::to_value(&a).unwrap_or_default() });
        }
        Ok((done, left))
    }
}
