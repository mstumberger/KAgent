//! `POST /api/alerts/:id/ack` and the items of `GET /api/alerts` (api.md; alerts.md section 1.1, rules 5 and 7): the owner's own acknowledge.
//! No `AppState` here, so the answers are tested as they are.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::super::{Alert, AlertManager, Severity};
use super::{always_asks, AckedBy, Shown};
use crate::remote::door::step_up_required;
use crate::server::HttpError;

/// `severity` and `count`: the alert as the page showed it, both or neither.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Body {
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    severity: Option<Severity>,
    #[serde(default)]
    count: Option<u32>,
}

/// An alert of the list, with `asks`: acknowledging it always asks (rule 2), so the page names it by its title.
pub fn item(alert: &Alert) -> Value {
    let mut v = serde_json::to_value(alert).unwrap_or_default();
    v["asks"] = json!(always_asks(alert));
    v
}

pub fn acknowledge(alerts: &AlertManager, id: &str, body: Option<Value>) -> Response {
    acknowledge_recorded(alerts, id, body, |data| alerts.record("watch", data)).into_response()
}

pub(super) fn acknowledge_recorded(alerts: &AlertManager, id: &str, body: Option<Value>, record: impl FnOnce(Value) -> anyhow::Result<()>) -> Result<Json<Value>, HttpError> {
    let body: Body = match body {
        Some(v) => serde_json::from_value(v).map_err(|e| HttpError(StatusCode::BAD_REQUEST, "invalid_input", e.to_string()))?,
        None => Body::default(),
    };
    let no_such = || HttpError(StatusCode::NOT_FOUND, "not_found", "no such alert".into());
    let now = alerts.get(id).ok_or_else(no_such)?;
    let named = body.severity.is_some();
    let seen = match (body.severity, body.count) {
        (Some(severity), Some(count)) => Alert { severity, count, ..now.clone() },
        (None, None) => now.clone(),
        _ => return Err(HttpError(StatusCode::BAD_REQUEST, "invalid_input", "give `severity` and `count` together: the alert as it was shown".into())),
    };
    // As the tool (rule 2): from a phone it is signed (remote.md section 9.2). `seen` too: one that becomes high after this line is
    // acknowledged only when it was shown as high.
    if kagent_core::audit::remote::unsigned() && (always_asks(&now) || always_asks(&seen)) {
        return Err(step_up_required());
    }
    let shown = if named { Shown::of(&seen) } else { Shown::as_it_is(&seen) };
    let (_, left) = alerts
        .ack_recorded(&[shown], body.note, AckedBy::new("owner"), "", record)
        .map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("not acknowledged: {e:#}")))?;
    // Without what was shown, one that is not open any more stays as it is (the button pressed twice).
    if let Some((_, why)) = left.first().filter(|_| named) {
        return Err(HttpError(StatusCode::CONFLICT, "changed", format!("not acknowledged: {why}")));
    }
    alerts.get(id).map(|a| Json(item(&a))).ok_or_else(no_such)
}

#[cfg(test)]
mod tests {
    use kagent_core::permission::PermissionMode;

    use super::super::super::AlertStatus;
    use super::super::test_rig::{rig, Rig};
    use super::*;

    fn post(r: &Rig, id: &str, body: Value) -> (u16, String) {
        match acknowledge_recorded(&r.alerts, id, Some(body), |d| r.alerts.record("watch", d)) {
            Ok(Json(a)) => (200, a["status"].as_str().unwrap().into()),
            Err(HttpError(status, code, _)) => (status.as_u16(), code.into()),
        }
    }

    fn conflict() -> (u16, String) {
        (409, "changed".into())
    }

    #[tokio::test]
    async fn an_alert_that_is_not_what_the_page_showed_is_a_409_and_stays_open() {
        let r = rig(PermissionMode::Ask).await;
        let ids = r.typical();
        // It happened again (one that always asks), it rose (a health one), it is not open any more.
        r.raise("persist-unit", Severity::Review, "Systemd unit changed: /etc/systemd/system/cups.service");
        assert_eq!(post(&r, &ids[2], json!({"severity": "review", "count": 1})), conflict());
        r.raise("disk-space", Severity::High, "Disk / is 91% full");
        assert_eq!(post(&r, &ids[5], json!({"severity": "info", "count": 1})), conflict());
        assert!(r.open() == 6 && r.records().is_empty(), "nothing is acknowledged or recorded");
        assert_eq!(post(&r, &ids[2], json!({"severity": "review", "count": 2})), (200, "acked".into()), "as it is now");
        assert_eq!(post(&r, &ids[2], json!({"severity": "review", "count": 2})), conflict(), "not open");
        // A health alert that repeats is still the one shown.
        r.raise("oom-kill", Severity::Review, "Out of memory: whoopsie was killed");
        assert_eq!(post(&r, &ids[4], json!({"severity": "review", "count": 1})), (200, "acked".into()));
        assert_eq!((r.open(), r.records().len()), (4, 2));
    }

    #[tokio::test]
    async fn the_other_answers() {
        let r = rig(PermissionMode::Ask).await;
        let ids = r.typical();
        for bad in [json!({"severity": "high"}), json!({"count": 1}), json!({"severity": "huge", "count": 1}), json!({"sevirity": "high"})] {
            assert_eq!(post(&r, &ids[0], bad), (400, "invalid_input".into()));
        }
        assert_eq!(post(&r, "alr_nope", json!({})), (404, "not_found".into()));
        assert_eq!(r.open(), 6);
        assert_eq!(post(&r, &ids[0], json!({"note": "mine"})), (200, "acked".into()), "one alert, as it is now");
        assert_eq!(post(&r, &ids[0], json!({})), (200, "acked".into()), "pressed twice");
        assert_eq!((r.records().len(), r.alerts.get(&ids[0]).unwrap().note.as_deref()), (1, Some("mine")));
    }

    #[tokio::test]
    async fn a_record_that_cannot_be_written_is_a_500_and_nothing_is_acknowledged() {
        let r = rig(PermissionMode::Ask).await;
        let ids = r.typical();
        let Err(HttpError(status, _, why)) = acknowledge_recorded(&r.alerts, &ids[0], None, |_| anyhow::bail!("the disk is full")) else { panic!("refused") };
        assert!(status == StatusCode::INTERNAL_SERVER_ERROR && why.contains("the disk is full"), "{status} {why}");
        assert_eq!((r.status(&ids[0]), r.open()), (AlertStatus::Open, 6));
    }

    /// What always asks needs the signature of a phone, also when the page of the phone says that it was shown as something else.
    #[tokio::test]
    async fn a_phone_signs_for_an_alert_that_always_asks_and_for_no_other() {
        use kagent_core::audit::remote::{scope, RemoteOrigin};
        let r = rig(PermissionMode::Ask).await;
        let ids = r.typical();
        let phone = |step_up| Some(RemoteOrigin { device: "d_a".into(), step_up, ..Default::default() });
        for id in &ids[..4] {
            for body in [json!({}), json!({"severity": "info", "count": 1})] {
                assert_eq!(scope(phone(false), async { post(&r, id, body) }).await, (403, "step_up_required".into()));
            }
        }
        // A plain one that the phone calls high could be high a moment later.
        assert_eq!(scope(phone(false), async { post(&r, &ids[4], json!({"severity": "high", "count": 1})) }).await, (403, "step_up_required".into()));
        assert!(r.open() == 6 && r.records().is_empty());
        assert_eq!(scope(phone(false), async { post(&r, &ids[4], json!({})) }).await, (200, "acked".into()));
        assert_eq!(scope(phone(true), async { post(&r, &ids[0], json!({})) }).await, (200, "acked".into()));
        assert_eq!(post(&r, &ids[1], json!({})), (200, "acked".into()), "the window");
    }

    #[tokio::test]
    async fn the_list_says_which_alerts_always_ask() {
        let r = rig(PermissionMode::Ask).await;
        let ids = r.typical();
        let asks: Vec<bool> = ids.iter().map(|id| item(&r.alerts.get(id).unwrap())["asks"].as_bool().unwrap()).collect();
        assert_eq!(asks, [true, true, true, true, false, false]);
    }
}
