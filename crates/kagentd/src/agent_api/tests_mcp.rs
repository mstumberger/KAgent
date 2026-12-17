//! `kagentd mcp` against the agent routes (agent-integration.md section 8): the tool set, a read, a refusal, a proposal that waits for the
//! owner with progress notifications, a denied one as an error.

use std::time::Duration;

use kagent_core::permission::{ApprovalDecision, ApprovalVia};
use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::tests::{rig, Rig};
use crate::agent_cli::client::Client;
use crate::mcp::{handle, Daemon};

pub(super) fn daemon(r: &Rig, token: &str) -> Daemon {
    Daemon { client: Client::at(r.base.clone(), token.to_string()), slice: 1 }
}

pub(super) async fn call(d: &Daemon, out: &mpsc::UnboundedSender<Value>, name: &str, args: Value, progress: Option<&str>) -> Value {
    let mut params = json!({"name": name, "arguments": args});
    if let Some(t) = progress {
        params["_meta"] = json!({"progressToken": t});
    }
    let r = handle(d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params}), out).await.unwrap();
    r["result"].clone()
}

pub(super) fn body(result: &Value) -> Value {
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn the_tools_read_are_refused_what_changes_and_everything_goes_through_the_agent_routes() {
    let r = rig().await;
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), mpsc::unbounded_channel());
    let listed = handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 8);
    let st = call(&d, &tx, "kagent_status", json!({}), None).await;
    assert_eq!((st["isError"].clone(), body(&st)["data"]["token"]["name"].clone()), (json!(false), json!("claude-code")));
    let ok = call(&d, &tx, "kagent_call", json!({"tool": "system_info"}), None).await;
    assert_eq!(ok["isError"], false);
    assert!(body(&ok)["data"]["output"].as_str().unwrap().starts_with("<<kagent-data "));
    let no = call(&d, &tx, "kagent_call", json!({"tool": "systemd", "input": {"action": "restart"}}), None).await;
    assert_eq!((no["isError"].clone(), body(&no)["error"]["code"].clone()), (json!(true), json!("needs_proposal")));
    assert_eq!(r.ran("systemd"), 0);
    let bad = call(&d, &tx, "nothing", json!({}), None).await;
    assert_eq!(bad["isError"], true);
    // A revoked token is an error result, not a way round.
    let gone = daemon(&r, "at_0000000000000000000000000000000000000000000000000000000000000000");
    assert_eq!(call(&gone, &tx, "kagent_status", json!({}), None).await["isError"], true);
}

#[tokio::test]
async fn apply_waits_for_the_owner_with_progress_and_returns_the_result() {
    let mut r = rig().await;
    let (d, (tx, mut rx)) = (daemon(&r, &r.token("claude-code")), mpsc::unbounded_channel());
    let made = call(&d, &tx, "kagent_propose", json!({"reason": "it hangs", "calls": [{"tool": "systemd", "input": {"action": "restart"}}]}), None).await;
    assert_eq!(made["isError"], false, "{made}");
    let id = body(&made)["data"]["proposalId"].as_str().unwrap().to_string();
    let card = loop {
        if let AgentEvent::ApprovalRequested(c) = r.events.recv().await.unwrap() {
            break c;
        }
    };
    let broker = r.agent.broker().clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(2500)).await;
        broker.resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click);
    });
    let done = call(&d, &tx, "kagent_apply", json!({"proposalId": id, "waitSec": 20}), Some("tok-1")).await;
    assert_eq!((done["isError"].clone(), body(&done)["data"]["status"].clone()), (json!(false), json!("applied")), "{done}");
    assert_eq!(r.ran("systemd"), 1);
    let mut progress = 0;
    while let Ok(n) = rx.try_recv() {
        if n["method"] == "notifications/progress" {
            assert_eq!(n["params"]["progressToken"], "tok-1");
            progress += 1;
        }
    }
    assert!(progress >= 1, "progress while the owner had not answered: {progress}");
}

#[tokio::test]
async fn a_denied_proposal_is_an_error_result_and_nothing_runs() {
    let mut r = rig().await;
    let (d, (tx, _rx)) = (daemon(&r, &r.token("a")), mpsc::unbounded_channel());
    let made = call(&d, &tx, "kagent_propose", json!({"reason": "r", "calls": [{"tool": "systemd", "input": {"action": "restart"}}]}), None).await;
    let id = body(&made)["data"]["proposalId"].as_str().unwrap().to_string();
    let card = loop {
        if let AgentEvent::ApprovalRequested(c) = r.events.recv().await.unwrap() {
            break c;
        }
    };
    r.agent.broker().resolve(&card.request_id, ApprovalDecision::Deny { reason: None }, ApprovalVia::Click);
    let res = call(&d, &tx, "kagent_apply", json!({"proposalId": id, "waitSec": 5}), None).await;
    assert_eq!((res["isError"].clone(), body(&res)["data"]["status"].clone()), (json!(true), json!("denied")));
    assert_eq!(r.ran("systemd"), 0);
    // Pending when the wait is over is an error result too (it did not finish), with the id to apply again.
    let again = call(&d, &tx, "kagent_propose", json!({"reason": "r", "calls": [{"tool": "systemd", "input": {"action": "restart"}}]}), None).await;
    let id2 = body(&again)["data"]["proposalId"].as_str().unwrap().to_string();
    let wait = call(&d, &tx, "kagent_apply", json!({"proposalId": id2, "waitSec": 0}), None).await;
    assert_eq!((wait["isError"].clone(), body(&wait)["data"]["status"].clone()), (json!(true), json!("pending_approval")));
}
