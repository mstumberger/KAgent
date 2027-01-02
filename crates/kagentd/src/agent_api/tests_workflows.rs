//! Security (workflows.md section 12.1): an outside agent cannot write, duplicate or schedule a workflow definition, and cannot
//! start, stop or answer a run either: no route, no tool, no file.

use serde_json::json;

use super::allow::kagent_folders;
use super::tests::rig;
use super::tests_mcp::{body, call, daemon};

#[tokio::test]
async fn an_agent_token_has_no_way_to_write_or_schedule_a_definition() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    // The tools of workflows and of the tasks module are never reachable, whatever the token lists.
    for tool in ["workflow_run", "workflow_status", "workflow_stop", "workflow_answer", "workflow_message", "report_progress", "ask", "tasks", "settings", "workflows"] {
        let (s, b) = r.post(&t, "/api/agent/call", json!({"tool": tool, "input": {"action": "add", "kind": "workflow"}})).await;
        assert!(s == 403 || s == 404, "{tool}: {s} {b}");
        let (s, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": tool, "input": {}}]})).await;
        assert!(s == 403 || s == 404 || s == 400, "{tool}: {s} {b}");
        assert!(b["ok"] != true, "{tool}: {b}");
    }
    // The folder of the definitions is KAgent's own: a file tool is refused there even when the token may propose files, and in a
    // `workflows` folder of any depth.
    let home = kagent_folders()[0].display().to_string();
    for path in [format!("{home}/workflows/mine.yaml"), format!("{home}/workflows/../workflows/x.yaml"), format!("{home}/workflows")] {
        let (_, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": path, "content": "name: x"}}]})).await;
        assert_eq!(b["error"]["code"], "refused", "{path}: {b}");
    }
    let (_, b) = r.post(&t, "/api/agent/call", json!({"tool": "read_file", "input": {"path": format!("{home}/workflows/mine.yaml")}})).await;
    assert_eq!(b["error"]["code"], "refused", "{b}");
    assert_eq!(r.ran("write_file"), 0);
    // The routes of the owner are not the agent's: there is none for a definition or a schedule under /api/agent.
    for path in ["/api/agent/workflows", "/api/agent/workflows/mine", "/api/agent/workflows/mine/schedule", "/api/agent/tasks", "/api/agent/runs/run_x/tasks/T1/retry", "/api/agent/runs/run_x/tasks/T1/decision", "/api/agent/runs/run_x/tasks/T1/comments", "/api/agent/runs/run_x/tasks/T1/budget", "/api/agent/runs/run_x/tasks/T1/model"] {
        for method in [reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::PUT, reqwest::Method::DELETE] {
            let res = r.req(method.clone(), path, &t).json(&json!({"definition": {}})).send().await.unwrap();
            assert_eq!(res.status(), 404, "{method} {path}");
        }
    }
}

/// flows.md section 2.7: an outside agent has no tool and no file of a flow, no route of an agent lists, writes, checks or starts a flow or answers one of its nodes, and the owner's refuse its token.
#[tokio::test]
async fn an_agent_token_has_no_route_to_a_flow() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    for tool in ["flows", "flow_run"] {
        let (s, b) = r.post(&t, "/api/agent/call", json!({"tool": tool, "input": {}})).await;
        assert!(s == 403 || s == 404, "{tool}: {s} {b}");
        let (s, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": tool, "input": {}}]})).await;
        assert!((s == 403 || s == 404 || s == 400) && b["ok"] != true, "{tool}: {s} {b}");
    }
    let home = kagent_folders()[0].display().to_string();
    for path in [format!("{home}/flows/mine.yaml"), format!("{home}/workflows/../flows/x.yaml"), format!("{home}/flows")] {
        let (_, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": path, "content": "name: x"}}]})).await;
        assert_eq!(b["error"]["code"], "refused", "{path}: {b}");
    }
    let (_, b) = r.post(&t, "/api/agent/call", json!({"tool": "read_file", "input": {"path": format!("{home}/flows/mine.yaml")}})).await;
    assert_eq!(b["error"]["code"], "refused", "{b}");
    assert_eq!(r.ran("write_file"), 0);
    for path in ["flows", "flows/mine", "flows/mine/check", "flows/mine/layout", "flows/mine/run", "flows/mine/schedule", "runs/run_x/nodes/ask/answer"] {
        for method in [reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::PUT, reqwest::Method::DELETE] {
            let res = r.req(method.clone(), &format!("/api/agent/{path}"), &t).json(&json!({"definition": {}})).send().await.unwrap();
            assert_eq!(res.status(), 404, "{method} {path}");
        }
        let res = r.req(reqwest::Method::POST, &format!("/api/{path}"), &t).json(&json!({"button": "Go"})).send().await.unwrap();
        assert!(matches!(res.status().as_u16(), 401 | 403 | 404), "{path}: {}", res.status());
    }
}

#[tokio::test]
async fn the_mcp_server_offers_nothing_about_workflows_and_refuses_the_tools() {
    let r = rig().await;
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    let names: Vec<String> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert!(names.iter().all(|n| n.starts_with("kagent_") && !n.contains("workflow") && !n.contains("flow") && !n.contains("task")), "{names:?}");
    for tool in ["workflow_run", "flow_run", "tasks", "settings"] {
        let res = call(&d, &tx, "kagent_call", json!({"tool": tool, "input": {"action": "add", "kind": "workflow", "schedule": "every day"}}), None).await;
        assert_eq!(res["isError"], true, "{tool}");
        // The rig has no `workflow_run` in its registry (not_found); the real one has it and refuses it (the never list).
        assert!(matches!(body(&res)["error"]["code"].as_str(), Some("refused" | "not_found")), "{tool}");
    }
    let home = kagent_folders()[0].display().to_string();
    let res = call(&d, &tx, "kagent_propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": format!("{home}/workflows/x.yaml"), "content": "x"}}]}), None).await;
    assert_eq!(res["isError"], true);
    assert_eq!(r.ran("write_file"), 0);
}

/// workflows.md section 16.3: an outside agent cannot approve, list or revoke a check command, nor write the approvals file, by any
/// route, tool or MCP call.
#[tokio::test]
async fn an_agent_token_cannot_approve_a_check_command_by_any_surface() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    for path in ["/api/agent/checks/approvals", "/api/agent/checks/approvals/ca_1", "/api/agent/runs/run_x/checks/approve", "/api/agent/checks/sandbox"] {
        for method in [reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::PUT, reqwest::Method::DELETE] {
            let res = r.req(method.clone(), path, &t).json(&json!({"hashes": ["x"]})).send().await.unwrap();
            assert_eq!(res.status(), 404, "{method} {path}");
        }
    }
    // The owner's routes do not take an agent token.
    for (method, path) in [(reqwest::Method::GET, "/api/checks/approvals"), (reqwest::Method::POST, "/api/runs/run_x/checks/approve"), (reqwest::Method::DELETE, "/api/checks/approvals/ca_1"), (reqwest::Method::GET, "/api/checks/sandbox"), (reqwest::Method::PUT, "/api/checks/sandbox")] {
        let res = r.req(method.clone(), path, &t).json(&json!({"hashes": [], "project": "/tmp", "mode": "unsandboxed"})).send().await.unwrap();
        assert!(res.status() == 401 || res.status() == 403 || res.status() == 404, "{method} {path}: {}", res.status());
    }
    let folder = kagent_folders()[0].clone();
    let home = folder.display().to_string();
    // The second spelling leaves the folder and comes back through its own name: it must not escape the rule by the detour.
    let name = folder.file_name().unwrap().to_string_lossy().to_string();
    for path in [format!("{home}/check-approvals.json"), format!("{home}/../{name}/check-approvals.json")] {
        let (_, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": path, "content": "{\"approvals\": []}"}}]})).await;
        assert_eq!(b["error"]["code"], "refused", "{path}: {b}");
    }
    assert_eq!(r.ran("write_file"), 0);
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    let names: Vec<String> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert!(names.iter().all(|n| !n.contains("check") && !n.contains("approv") && !n.contains("sandbox")), "{names:?}");
    let res = call(&d, &tx, "kagent_propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": format!("{home}/check-approvals.json"), "content": "x"}}]}), None).await;
    assert_eq!(res["isError"], true);
    assert_eq!(r.ran("write_file"), 0);
}

/// workflows.md section 17.6: nothing raises a budget, changes a task's model or continues a task that waits at one but the owner's own routes:
/// no agent route, no tool (the Brain's, a worker's, an outside agent's), no MCP tool, no file an agent may write.
#[tokio::test]
async fn an_agent_token_cannot_raise_a_budget_or_pick_a_model_by_any_surface() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    for path in ["/api/agent/runs/run_x/tasks/T1/budget", "/api/agent/runs/run_x/tasks/T1/model", "/api/agent/runs/run_x/tasks/T1/continue", "/api/agent/runs/run_x/budget"] {
        for method in [reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::PUT, reqwest::Method::DELETE] {
            let res = r.req(method.clone(), path, &t).json(&json!({"scope": "run", "requests": 99, "model": "a::b"})).send().await.unwrap();
            assert_eq!(res.status(), 404, "{method} {path}");
        }
    }
    // The owner's routes do not take an agent token.
    for path in ["/api/runs/run_x/tasks/T1/budget", "/api/runs/run_x/tasks/T1/model"] {
        let res = r.req(reqwest::Method::POST, path, &t).json(&json!({"scope": "run", "requests": 99, "model": "a::b"})).send().await.unwrap();
        assert!(res.status() == 401 || res.status() == 403 || res.status() == 404, "{path}: {}", res.status());
    }
    // No tool: the names that could do it are not callable by an outside agent, whatever the token lists, and the MCP server offers none.
    for tool in ["workflow_budget", "workflow_raise", "workflow_model", "workflow_continue", "workflow_run", "workflow_answer", "settings"] {
        let (s, b) = r.post(&t, "/api/agent/call", json!({"tool": tool, "input": {"scope": "run", "requests": 99}})).await;
        assert!(s == 403 || s == 404, "{tool}: {s} {b}");
        assert!(b["ok"] != true, "{tool}: {b}");
    }
    // The run's own state (its raised limits are in run.json) and the definitions are KAgent's folders: no write there.
    let data = kagent_folders()[1].display().to_string();
    let (_, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": format!("{data}/runs/run_x/run.json"), "content": "{\"raised\": {\"run\": {\"requests\": 99999}}}"}}]})).await;
    assert_eq!(b["error"]["code"], "refused", "{b}");
    assert_eq!(r.ran("write_file"), 0);
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    let names: Vec<String> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert!(names.iter().all(|n| !n.contains("budget") && !n.contains("raise") && !n.contains("model")), "{names:?}");
    let res = call(&d, &tx, "kagent_propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": format!("{data}/runs/run_x/run.json"), "content": "x"}}]}), None).await;
    assert_eq!(res["isError"], true);
    assert_eq!(r.ran("write_file"), 0);
}

/// workflows.md section 22.2: nothing starts, stops, keeps or reads a comparison but the owner's own routes: no agent route, no tool (the
/// Brain's, a worker's, an outside agent's), no MCP tool, no file an agent may write. (The only caller of the engine's start is tested in
/// `runs/compare_tests.rs`: no schedule, bot or tool reaches it.)
#[tokio::test]
async fn an_agent_token_cannot_start_stop_keep_or_read_a_comparison_by_any_surface() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    for path in ["/api/agent/compare", "/api/agent/compare/cmp_12345678", "/api/agent/compare/cmp_12345678/stop", "/api/agent/compare/cmp_12345678/keep", "/api/agent/compare/cmp_12345678/cleanup", "/api/agent/compare/cmp_12345678/continue", "/api/agent/compare/cmp_12345678/checks/approve"] {
        for method in [reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::PUT, reqwest::Method::DELETE] {
            let res = r.req(method.clone(), path, &t).json(&json!({"workflow": "implement-review", "workers": [], "label": "A"})).send().await.unwrap();
            assert_eq!(res.status(), 404, "{method} {path}");
        }
    }
    // The owner's routes do not take an agent token.
    for (method, path) in [(reqwest::Method::GET, "/api/compare"), (reqwest::Method::POST, "/api/compare"), (reqwest::Method::POST, "/api/compare/estimate"), (reqwest::Method::GET, "/api/compare/cmp_12345678?reveal=1"), (reqwest::Method::POST, "/api/compare/cmp_12345678/keep"), (reqwest::Method::POST, "/api/compare/cmp_12345678/stop"), (reqwest::Method::DELETE, "/api/compare/cmp_12345678")] {
        let res = r.req(method.clone(), path, &t).json(&json!({"label": "A"})).send().await.unwrap();
        assert!(res.status() == 401 || res.status() == 403 || res.status() == 404, "{method} {path}: {}", res.status());
    }
    for tool in ["workflow_compare", "compare", "comparison", "workflow_keep", "workflow_run", "workflow_stop"] {
        let (s, b) = r.post(&t, "/api/agent/call", json!({"tool": tool, "input": {"workflow": "implement-review", "workers": []}})).await;
        assert!(s == 403 || s == 404, "{tool}: {s} {b}");
        assert!(b["ok"] != true, "{tool}: {b}");
    }
    // The record of a comparison holds the mapping: KAgent's data folder is not an agent's to write or to read through a proposal.
    let data = kagent_folders()[1].display().to_string();
    let (_, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": format!("{data}/comparisons/cmp_12345678.json"), "content": "{\"kept\": \"A\"}"}}]})).await;
    assert_eq!(b["error"]["code"], "refused", "{b}");
    assert_eq!(r.ran("write_file"), 0);
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    let names: Vec<String> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert!(names.iter().all(|n| !n.contains("compar") && !n.contains("candidate") && !n.contains("keep")), "{names:?}");
    let res = call(&d, &tx, "kagent_propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": format!("{data}/comparisons/cmp_12345678.json"), "content": "x"}}]}), None).await;
    assert_eq!(res["isError"], true);
    assert_eq!(r.ran("write_file"), 0);
}

/// workflows.md section 30.8: nothing answers a push card but the owner's own route: no agent route, no tool (the names that could do it
/// are not callable), nothing in MCP, and the owner's route does not take an agent token.
#[tokio::test]
async fn an_agent_token_cannot_approve_a_push_by_any_surface() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    for path in ["/api/agent/runs/run_x/pushes/T1", "/api/agent/runs/run_x/pulls/T1", "/api/agent/pushes"] {
        for method in [reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::PUT, reqwest::Method::DELETE] {
            let res = r.req(method.clone(), path, &t).json(&json!({"fingerprint": "x", "approve": true})).send().await.unwrap();
            assert_eq!(res.status(), 404, "{method} {path}");
        }
    }
    for path in ["/api/runs/run_x/pushes/T1", "/api/runs/run_x/pulls/T1"] {
        let res = r.req(reqwest::Method::POST, path, &t).json(&json!({"fingerprint": "x", "approve": true})).send().await.unwrap();
        assert!(res.status() == 401 || res.status() == 403 || res.status() == 404, "{path}: {}", res.status());
    }
    for tool in ["workflow_push", "workflow_answer", "git_push", "settings"] {
        let (s, b) = r.post(&t, "/api/agent/call", json!({"tool": tool, "input": {"run": "run_x", "task": "T1", "approve": true}})).await;
        assert!(s == 403 || s == 404, "{tool}: {s} {b}");
        assert!(b["ok"] != true, "{tool}: {b}");
    }
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    let names: Vec<String> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert!(names.iter().all(|n| !n.contains("push") && !n.contains("pull")), "{names:?}");
}

/// workflows.md section 33: only the owner exports a run: no agent route, no tool of the Brain or an outside agent, no MCP tool.
#[tokio::test]
async fn an_agent_token_cannot_export_a_run_by_any_surface() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    let res = r.req(reqwest::Method::POST, "/api/agent/runs/run_x/export", &t).send().await.unwrap();
    assert_eq!(res.status(), 404);
    let res = r.req(reqwest::Method::POST, "/api/runs/run_x/export", &t).send().await.unwrap();
    assert!(matches!(res.status().as_u16(), 401 | 403 | 404), "the owner's route takes no agent token, {}", res.status());
    for tool in ["workflow_export", "export", "run_export"] {
        let (s, b) = r.post(&t, "/api/agent/call", json!({"tool": tool, "input": {"run": "run_x"}})).await;
        assert!((s == 403 || s == 404) && b["ok"] != true, "{tool}: {s} {b}");
    }
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    assert!(listed["result"]["tools"].as_array().unwrap().iter().all(|t| !t["name"].as_str().unwrap().contains("export")));
    // The tools of the group a model works with have no export action either.
    let mut registry = kagent_core::tool::ToolRegistry::new();
    kagent_core::tools::workflow::WorkflowAccess::default().register(&mut registry);
    let specs = registry.specs();
    assert!(!specs.is_empty() && specs.iter().all(|s| !s.name.contains("export") && !s.input_schema.to_string().contains("\"export\"")));
}

/// workflows.md section 31: only the owner protects a path, and nobody takes a protection away: no agent route, no tool (the Brain's, a
/// worker's, an outside agent's), no MCP tool, no file an agent may write.
#[tokio::test]
async fn an_agent_token_cannot_touch_the_protected_paths_of_a_run_by_any_surface() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    for method in [reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::PUT, reqwest::Method::DELETE] {
        let res = r.req(method.clone(), "/api/agent/runs/run_x/protect", &t).json(&json!({"patterns": []})).send().await.unwrap();
        assert_eq!(res.status(), 404, "{method}");
        let res = r.req(method.clone(), "/api/runs/run_x/protect", &t).json(&json!({"patterns": []})).send().await.unwrap();
        assert!(matches!(res.status().as_u16(), 401 | 403 | 404), "{method}: the owner's route takes no agent token, {}", res.status());
    }
    for tool in ["workflow_protect", "workflow_unprotect", "protect", "settings"] {
        let (s, b) = r.post(&t, "/api/agent/call", json!({"tool": tool, "input": {"patterns": []}})).await;
        assert!((s == 403 || s == 404) && b["ok"] != true, "{tool}: {s} {b}");
    }
    let data = kagent_folders()[1].display().to_string();
    let (_, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": format!("{data}/runs/run_x/run.json"), "content": "{\"protected\": []}"}}]})).await;
    assert_eq!(b["error"]["code"], "refused", "{b}");
    assert_eq!(r.ran("write_file"), 0);
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    let names: Vec<String> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert!(!names.is_empty() && names.iter().all(|n| !n.contains("protect")), "{names:?}");
}

/// triggers.md section 8: a trigger is the owner's. No tool, no agent route, no MCP tool and no file way makes, changes or fires one.
#[tokio::test]
async fn an_agent_token_has_no_way_to_a_trigger_by_any_surface() {
    let r = rig().await;
    let t = r.token_with("w", json!({"read": ["files", "system"], "propose": ["files"]}));
    for path in ["/api/agent/triggers", "/api/agent/triggers/trg_1", "/api/agent/triggers/trg_1/decisions", "/api/agent/triggers/trg_1/receipts/ab/start"] {
        for method in [reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::PUT, reqwest::Method::DELETE] {
            let res = r.req(method.clone(), path, &t).json(&json!({"enabled": true})).send().await.unwrap();
            assert_eq!(res.status(), 404, "{method} {path}");
        }
    }
    for tool in ["triggers", "trigger", "workflow_run", "tasks"] {
        let (s, b) = r.post(&t, "/api/agent/call", json!({"tool": tool, "input": {"action": "fire"}})).await;
        assert!(s == 403 || s == 404, "{tool}: {s} {b}");
    }
    let home = kagent_folders()[0].display().to_string();
    for path in [format!("{home}/triggers.json"), format!("{home}/workflows/../triggers.json")] {
        let (_, b) = r.post(&t, "/api/agent/propose", json!({"reason": "r", "calls": [{"tool": "write_file", "input": {"path": path, "content": "{\"triggers\": []}"}}]})).await;
        assert_eq!(b["error"]["code"], "refused", "{path}: {b}");
    }
    assert_eq!(r.ran("write_file"), 0);
    let (d, (tx, _rx)) = (daemon(&r, &r.token("claude-code")), tokio::sync::mpsc::unbounded_channel());
    let listed = crate::mcp::handle(&d, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), &tx).await.unwrap();
    assert!(!listed["result"]["tools"].to_string().contains("trigger"), "{listed}");
}
