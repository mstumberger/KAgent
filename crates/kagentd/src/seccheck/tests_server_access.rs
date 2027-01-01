//! V6 for a server (security-checks.md section 18.1): where a run is refused, ssh is not started at all.

use kagent_core::model::CallSource;
use kagent_core::protocol::ToolCallStatus;
use serde_json::json;

use super::checks;
use super::test_rig::DAY;
use super::tests_server_proof::server;
use super::tests_server_rig::Fake;
use super::tests_tool::desk;
use super::settings::Kind;

#[tokio::test]
async fn switched_off_unproven_lapsed_or_a_host_for_an_id_start_no_ssh() {
    let (r, f, t, _) = server("printf ''");
    let start = |id: &str| {
        let sec = r.sec.clone();
        let id = id.to_string();
        async move { sec.start(&id, checks::SERVER_LISTEN, "owner").await.err().map(|e| e.code) }
    };
    assert_eq!(start(&t.id).await, Some("not_proven"));
    for host in ["web1", "example.org", "user@web1", "-oProxyCommand=id"] {
        assert_eq!(start(host).await, Some("not_found"), "{host}");
    }
    r.sec.store.proof_result(&t, Ok(("file", r.sec.now()))).unwrap();
    r.pass(31 * DAY);
    assert_eq!(start(&t.id).await, Some("lapsed"));
    r.owner_sets(json!({"enabled": false, "targets": r.sec.config().targets}));
    assert_eq!(start(&t.id).await, Some("off"));
    assert!(f.calls().is_empty());
}

#[tokio::test]
async fn a_turn_the_owner_did_not_start_runs_no_server_check() {
    let d = desk(true).await;
    let f = Fake::new(d.r.dir.path(), "printf ''");
    let t = d.r.sec.add_target(Kind::Server, "web1", None).unwrap();
    d.r.sec.store.proof_result(&t, Ok(("file", d.r.sec.now()))).unwrap();
    let input = json!({"action": "run", "target": t.id, "check": checks::SERVER_LISTEN});
    for source in [CallSource::Task, CallSource::Subagent] {
        let (cards, status, text) = d.run(&d.session, "turn", source, input.clone()).await;
        assert!(cards.is_empty() && status == ToolCallStatus::Denied, "{source:?}: {text}");
    }
    let (cards, _, text) = d.chat(json!({"action": "run", "target": "web1", "check": checks::SERVER_LISTEN})).await;
    assert!(cards.is_empty(), "{text}");
    let (cards, _, text) = d.chat(json!({"action": "run", "target": t.id, "check": checks::SERVER_LISTEN, "command": "id"})).await;
    assert!(cards.is_empty(), "{text}");
    assert!(f.calls().is_empty());
}
