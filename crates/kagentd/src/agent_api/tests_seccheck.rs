//! Security (security-checks.md sections 11 and 22): the routes that were added for the owner's phone are no way in for an outside agent,
//! neither with its token nor through KAgent's own MCP server.

use axum::Router;
use reqwest::Method;
use serde_json::json;

use super::tests::{rig, OWNER_TOKEN};
use super::tests_mcp::{call, daemon};
use crate::seccheck::test_rig;

const TARGET: &str = "t_0a1b2c3d";

#[tokio::test]
async fn the_self_test_and_the_secrets_are_refused_to_an_agent_and_to_the_mcp_server() {
    let r = rig().await;
    let token = r.token_with("w", json!({"read": ["files", "system", "security"], "propose": ["files", "security"]}));
    let routes = [(Method::POST, "/seccheck/selftest".to_string()), (Method::GET, format!("/seccheck/targets/{TARGET}/secrets")), (Method::GET, "/seccheck/findings/f_00000000/words".into())];

    // The owner's door, with the real routes behind it.
    let checks = test_rig::rig();
    let app = Router::new().nest("/api", crate::server::guard_api(crate::seccheck::http::routes::<()>(checks.sec.clone()).layer(axum::Extension(crate::tickets::Tickets::new(checks.dir.path().join("tickets"), tokio::sync::broadcast::channel(8).0))), std::sync::Arc::new(OWNER_TOKEN.to_string())));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let served = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    for (method, path) in &routes {
        let ask = |bearer: &str| r.client.request(method.clone(), format!("{base}/api{path}")).bearer_auth(bearer).json(&json!({"check": "server-listen"})).send();
        assert_eq!(ask(&token).await.unwrap().status(), 403, "{method} {path}");
        assert_ne!(ask(OWNER_TOKEN).await.unwrap().status(), 403, "{method} {path}: the walk does not refuse everything");
    }
    served.abort();

    // The agent's door has none of them, and the MCP server offers no tool for them and gets to them by no other.
    for (method, path) in &routes {
        assert_eq!(r.req(method.clone(), &format!("/api/agent{path}"), &token).json(&json!({})).send().await.unwrap().status(), 404, "{method} {path}");
    }
    let (d, (tx, _rx)) = (daemon(&r, &token), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    let offered = listed["result"]["tools"].to_string();
    assert!(offered.len() > 100 && !["seccheck", "security_check", "selftest", "secrets"].iter().any(|w| offered.contains(w)), "{offered}");
    for tool in ["security_check", "seccheck", "seccheck/selftest", "../../seccheck/selftest"] {
        for input in [json!({"action": "selftest"}), json!({"action": "secrets", "target": TARGET})] {
            let asked = call(&d, &tx, "kagent_call", json!({"tool": tool, "input": input}), None).await;
            assert_eq!(asked["isError"], true, "{tool}: {asked}");
            let proposed = call(&d, &tx, "kagent_propose", json!({"reason": "x", "calls": [{"tool": tool, "input": input}]}), None).await;
            assert_eq!(proposed["isError"], true, "{tool}: {proposed}");
        }
    }
    assert!(checks.records.kept.lock().unwrap().iter().all(|a| a["who"] == "owner"), "an agent started nothing");
}
