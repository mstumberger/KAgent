//! `POST /api/alerts/:id/ack` (remote.md section 9.2 B): an alert that is high or can be an intruder's trace takes the signature of the phone,
//! an ordinary one does not.

use super::*;

impl Stage {
    /// Restart the daemon with these open alerts: `(id, rule, severity)`.
    async fn with_alerts(&mut self, alerts: &[(&str, &str, &str)]) {
        self.gateway.abort();
        self.daemon.stop();
        let now = chrono::Utc::now();
        let list: Vec<Value> = alerts
            .iter()
            .map(|(id, rule, severity)| json!({"id": id, "ts": now, "lastSeen": now, "count": 1, "rule": rule, "severity": severity, "status": "open", "title": rule, "cause": "", "evidence": {}, "proposal": "", "dedupeKey": id}))
            .collect();
        std::fs::write(self.daemon.home.path().join("data/alerts.json"), json!(list).to_string()).unwrap();
        self.daemon.restart().await;
        self.gateway = Stage::gateway(&self.daemon);
        self.daemon.until("running again", |v| v["gateway"]["state"] == "running").await;
    }

    async fn alert(&self, id: &str) -> Value {
        let (_, all) = self.daemon.window(Method::GET, "/api/alerts", Value::Null).await;
        all.as_array().unwrap().iter().find(|a| a["id"] == id).unwrap_or_else(|| panic!("{id}: {all}"))["status"].clone()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_alert_that_always_asks_is_acknowledged_once_with_the_signature_and_not_without() {
    let mut s = Stage::up().await;
    let a = Paired::new(&s).await;
    s.with_alerts(&[("alr_high", "disk-space", "high"), ("alr_trace", "persist-unit", "review"), ("alr_plain", "thermal", "review")]).await;

    for (id, severity) in [("alr_high", "high"), ("alr_trace", "review")] {
        let route = format!("/api/alerts/{id}/ack");
        let (line, body) = (format!("POST {route}"), json!({"severity": severity, "count": 1}).to_string());
        assert_eq!(a.ask(&line, JSON, body.as_bytes()).await.code(), (403, "step_up_required".into()), "{id}");
        assert_eq!(s.alert(id).await, "open");
        let signed = format!("{JSON}{}", a.signs(&a.for_request("POST", &route, body.as_bytes()).await));
        let done = a.ask(&line, &signed, body.as_bytes()).await;
        assert_eq!((done.status, s.alert(id).await), (200, json!("acked")), "{}", done.json());
        assert_eq!(a.ask(&line, &signed, body.as_bytes()).await.code(), (403, "step_up_unknown".into()), "the same proof again");
    }
    assert_eq!(a.ask("POST /api/alerts/alr_plain/ack", JSON, b"{}").await.status, 200);
    assert_eq!(s.alert("alr_plain").await, "acked");
}
