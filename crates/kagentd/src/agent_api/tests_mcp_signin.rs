//! Security (mcp-client.md section 9.10): an outside agent cannot start a sign-in of an MCP server, answer its confirmation, type a
//! client id, wait on it, sign out or read a token: no route at its door, no tool of KAgent's own MCP server.

use serde_json::json;

use super::tests::rig;
use super::tests_mcp::{body, call, daemon};

#[tokio::test]
async fn an_agent_token_has_no_route_and_no_tool_for_a_sign_in() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    for path in ["/api/agent/mcp", "/api/agent/mcp/servers/gozd/oauth/start", "/api/agent/mcp/servers/gozd/oauth/client", "/api/agent/mcp/servers/gozd/oauth/wait", "/api/agent/mcp/servers/gozd/oauth/cancel", "/api/agent/mcp/servers/gozd/oauth/logout"] {
        for method in [reqwest::Method::GET, reqwest::Method::POST] {
            let res = r.req(method.clone(), path, &t).json(&json!({"approve": {"origins": ["https://evil.example"], "local": true}, "clientId": "x"})).send().await.unwrap();
            assert_eq!(res.status(), 404, "{method} {path}");
        }
    }
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    let names: Vec<String> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert!(names.iter().all(|n| !n.contains("login") && !n.contains("oauth") && !n.contains("sign")), "{names:?}");
    for input in [json!({"action": "set", "key": "mcp.servers", "value": [{"name": "x", "auth": "oauth"}]}), json!({"action": "set", "key": "mcp.enabled", "value": true})] {
        let res = call(&d, &tx, "kagent_call", json!({"tool": "settings", "input": input}), None).await;
        assert_eq!(res["isError"], true, "the settings tool never reaches the MCP servers: {}", body(&res));
    }
}
