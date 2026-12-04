//! workflows.md section 18.4: nothing writes or resets the scorecard but the engine (when a run ends) and the owner's Reset. An outside agent has no
//! route, no tool and no MCP tool for it, and cannot write its file.

use serde_json::json;

use super::allow::kagent_folders;
use super::tests::rig;
use super::tests_mcp::{body, call, daemon};

#[tokio::test]
async fn an_agent_token_cannot_read_write_or_reset_the_scorecard_by_any_surface() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    for path in ["/api/agent/scorecard", "/api/agent/scorecard/reset", "/api/agent/runs/scorecard"] {
        for method in [reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::PUT, reqwest::Method::DELETE] {
            let res = r.req(method.clone(), path, &t).json(&json!({"confirm": true})).send().await.unwrap();
            assert_eq!(res.status(), 404, "{method} {path}");
        }
    }
    // The owner's routes do not take an agent token.
    for (method, path) in [(reqwest::Method::GET, "/api/scorecard"), (reqwest::Method::POST, "/api/scorecard/reset"), (reqwest::Method::DELETE, "/api/scorecard")] {
        let res = r.req(method.clone(), path, &t).json(&json!({"confirm": true})).send().await.unwrap();
        assert!(res.status() == 401 || res.status() == 403 || res.status() == 404 || res.status() == 405, "{method} {path}: {}", res.status());
    }
    // No tool resets or writes it: the Brain's `workflow_status` reads (it has no `reset` input), and the names that could write are not callable.
    for tool in ["workflow_scorecard", "scorecard", "workflow_status", "settings"] {
        let (s, b) = r.post(&t, "/api/agent/call", json!({"tool": tool, "input": {"scorecard": true, "reset": true, "confirm": true}})).await;
        assert!(s == 403 || s == 404, "{tool}: {s} {b}");
        assert!(b["ok"] != true, "{tool}: {b}");
    }
    // The file is in KAgent's data folder and protected: a file tool is refused there, in any written form.
    let data = kagent_folders()[1].clone();
    let name = data.file_name().unwrap().to_string_lossy().to_string();
    for path in [format!("{}/scorecard.jsonl", data.display()), format!("{}/../{name}/scorecard.jsonl", data.display())] {
        let (_, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": path, "content": "{}"}}]})).await;
        assert_eq!(b["error"]["code"], "refused", "{path}: {b}");
    }
    assert_eq!(r.ran("write_file"), 0);
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    let names: Vec<String> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert!(names.iter().all(|n| !n.contains("scorecard")), "{names:?}");
    let res = call(&d, &tx, "kagent_call", json!({"tool": "workflow_status", "input": {"scorecard": true}}), None).await;
    assert_eq!(res["isError"], true, "{}", body(&res));
    let res = call(&d, &tx, "kagent_propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": format!("{}/scorecard.jsonl", data.display()), "content": "x"}}]}), None).await;
    assert_eq!(res["isError"], true);
    assert_eq!(r.ran("write_file"), 0);
}
