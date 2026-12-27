//! `undo_change` of a router change (network-guard.md sections 5.4 and 22.5): it acts only on the registry row of its own record, is
//! refused once that row has ended, and a lockdown is ended only by the owner's own window, never by a model's call. Each fails on the
//! code before the review, which removed the address of the record (any newer entry of it) and let any session end a lockdown.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::actions::{self, Who};
use super::tests::{rig, Rig};
use super::tests_owner::lan;
use super::{lockdown, quarantine, BlockRequest, BLOCK_LIST, LOCKDOWN_LIST, QUARANTINE_LIST};
use kagent_core::journal::{ChangeJournal, ChangeStatus};
use kagent_core::tool::{ToolContext, ToolServices, UndoHandler, UndoOutcome};

fn with_rule(r: &Rig) {
    r.fake.state.lock().unwrap().fixtures.insert("/ip/firewall/filter".into(), json!([{".id": "*9", "chain": "forward", "action": "drop", "comment": "kagent:lockdown", "disabled": "false"}]));
}

fn entries(r: &Rig, list: &str) -> Vec<Value> {
    r.fake.state.lock().unwrap().lists.iter().filter(|e| e["list"] == list).cloned().collect()
}

/// The newest journal record of a tool.
fn change(r: &Rig, tool: &str) -> String {
    r.net.guard.journal().unwrap().list(50).into_iter().find(|c| c.tool == tool).unwrap().id
}

/// `undo_change` as it runs for a session: the owner's Changes route is session `ui` with a call id `ui_...` (api.rs); anything else is
/// a model's call (chat, voice, a worker, an agent token).
async fn undo(r: &Rig, id: &str, session: &str, call: &str) -> (bool, String) {
    let journal = Arc::new(ChangeJournal::new(r.dir.path().join("changes")).unwrap());
    let services = Arc::new(ToolServices::new(journal, Arc::new(kagent_core::tools::privop::PrivClient::with_path("/nonexistent/kagent-priv"))));
    services.undo.write().unwrap().push(r.net.clone());
    let mut ctx = ToolContext::standalone(Duration::from_secs(30), 64 * 1024);
    (ctx.session_id, ctx.call_id, ctx.services) = (session.into(), call.into(), Some(services));
    let out = kagent_core::tools::undo::run_undo(&ctx, id).await.unwrap();
    (!out.is_error, out.content)
}

const OWNER: (&str, &str) = ("ui", "ui_0123456789abcdef");

#[tokio::test]
async fn an_old_lockdown_record_never_ends_the_lockdown_that_is_on_now() {
    let r = rig(true).await;
    with_rule(&r);
    assert!(lockdown::start(&r.net, Some(10), &Who::owner()).await.unwrap().ok);
    let old = change(&r, "network_lockdown");
    assert!(lockdown::end(&r.net, &Who::owner()).await.unwrap().ok);
    let now = lockdown::start(&r.net, Some(20), &Who::owner()).await.unwrap();
    assert!(now.ok);
    let writes = r.fake.writes().len();
    let (ok, text) = undo(&r, &old, OWNER.0, OWNER.1).await;
    assert!(!ok && text.contains("ended"), "{text}");
    assert_eq!(entries(&r, LOCKDOWN_LIST).len(), 1, "the lockdown on now stays");
    assert_eq!(r.fake.writes().len(), writes, "nothing was sent");
    // Its own record ends it.
    let (ok, text) = undo(&r, &change(&r, "network_lockdown"), OWNER.0, OWNER.1).await;
    assert!(ok, "{text}");
    assert!(entries(&r, LOCKDOWN_LIST).is_empty());
}

#[tokio::test]
async fn an_old_block_or_quarantine_record_never_removes_a_newer_one_of_the_same_address() {
    let r = rig(true).await;
    lan(&r).await;
    let req = |a: &str| BlockRequest { address: a.into(), minutes: Some(60), ..Default::default() };
    assert!(actions::block(&r.net, &req("203.0.113.9"), &Who::owner()).await.unwrap().ok);
    let old = change(&r, "router_block_ip");
    actions::unblock(&r.net, "203.0.113.9", false, &Who::owner()).await.unwrap();
    assert!(actions::block(&r.net, &req("203.0.113.9"), &Who::owner()).await.unwrap().ok);
    let (ok, text) = undo(&r, &old, "chat-1", "call-1").await;
    assert!(!ok && text.contains("ended"), "{text}");
    assert_eq!(entries(&r, BLOCK_LIST).len(), 1, "the newer block stays");
    let (ok, text) = undo(&r, &change(&r, "router_block_ip"), "chat-1", "call-2").await;
    assert!(ok, "a model may still undo its own block: {text}");
    assert!(entries(&r, BLOCK_LIST).is_empty());

    assert!(quarantine::quarantine(&r.net, "192.168.88.20", &req(""), &Who::owner()).await.unwrap().ok);
    let old = change(&r, "network_quarantine");
    actions::release(&r.net, "192.168.88.20", false, &Who::owner()).await.unwrap();
    assert!(quarantine::quarantine(&r.net, "192.168.88.20", &req(""), &Who::owner()).await.unwrap().ok);
    let (ok, text) = undo(&r, &old, "chat-1", "call-3").await;
    assert!(!ok && text.contains("ended"), "{text}");
    assert_eq!(entries(&r, QUARANTINE_LIST).len(), 1, "the newer quarantine stays");
}

fn ctx(session: &str, call: &str) -> ToolContext {
    let mut c = ToolContext::standalone(Duration::from_secs(30), 64 * 1024);
    (c.session_id, c.call_id) = (session.into(), call.into());
    c
}

#[tokio::test]
async fn no_model_session_ends_a_lockdown_and_the_owners_changes_route_does() {
    let r = rig(true).await;
    with_rule(&r);
    assert!(lockdown::start(&r.net, None, &Who::owner()).await.unwrap().ok);
    let id = change(&r, "network_lockdown");
    let undo_value = r.net.guard.journal().unwrap().get(&id).unwrap().undo.unwrap();
    // A chat turn (any mode), a voice call, a worker, an agent token's proposal, and a forged `ui` session with a model's call id.
    for (session, call) in [("6f1c-chat", "toolu_01"), ("voice-1", "live_7"), ("worker-run-3", "call_9"), ("agent:at_x", "agent_1"), ("ui", "toolu_02"), ("", "")] {
        let o = UndoHandler::undo_from(&*r.net, &undo_value, &ctx(session, call)).await;
        assert!(matches!(&o, UndoOutcome::Refused(t) if t.contains("owner")), "{session}/{call}: {o:?}");
    }
    // The handler called without a caller (any other path) refuses too.
    let (ok, _) = UndoHandler::undo(&*r.net, &undo_value).await;
    assert!(!ok);
    // The whole `undo_change` of a chat session: refused, and the change stays as it was (applied), so the owner's Undo still works.
    let (ok, text) = undo(&r, &id, "6f1c-chat", "toolu_03").await;
    assert!(!ok && text.contains("owner") && text.contains("stays as it was"), "{text}");
    assert_eq!(entries(&r, LOCKDOWN_LIST).len(), 1, "the lockdown stays");
    assert!(!r.fake.writes().iter().any(|w| w.method == "DELETE"), "nothing was deleted");
    assert_eq!(r.net.guard.journal().unwrap().get(&id).unwrap().status, ChangeStatus::Applied);
    // The owner's Changes route undoes that same record.
    let (ok, text) = undo(&r, &id, OWNER.0, OWNER.1).await;
    assert!(ok, "{text}");
    assert!(entries(&r, LOCKDOWN_LIST).is_empty());
    assert_eq!(r.net.guard.journal().unwrap().get(&id).unwrap().status, ChangeStatus::Undone);
}

/// remote.md section 9.2: a phone's call comes as session `ui` too, and is the owner's only when its card was signed.
#[tokio::test]
async fn a_phone_ends_a_lockdown_only_with_its_signature() {
    use kagent_core::audit::remote::{answered_call, scope, RemoteOrigin};
    let r = rig(true).await;
    with_rule(&r);
    assert!(lockdown::start(&r.net, None, &Who::owner()).await.unwrap().ok);
    let id = change(&r, "network_lockdown");
    let phone = || Some(RemoteOrigin { device: "d_1a2b3c4d".into(), ..Default::default() });
    let (ok, text) = scope(phone(), undo(&r, &id, OWNER.0, OWNER.1)).await;
    assert!(!ok && text.contains("only the owner"), "{text}");
    let (ok, text) = scope(phone(), answered_call(true, undo(&r, &id, "6f1c-chat", "toolu_03"))).await;
    assert!(!ok && text.contains("only the owner"), "a model's call, signed or not: {text}");
    assert_eq!(entries(&r, LOCKDOWN_LIST).len(), 1, "the lockdown stays");
    let (ok, text) = scope(phone(), answered_call(true, undo(&r, &id, OWNER.0, OWNER.1))).await;
    assert!(ok, "{text}");
    assert!(entries(&r, LOCKDOWN_LIST).is_empty());
}
