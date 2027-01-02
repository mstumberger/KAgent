//! The store of the flows (flows.md sections 2.1 and 2.9): the routes' functions over a temporary folder.

use axum::http::StatusCode;
use serde_json::{json, Value};

use super::tests::rig;
use crate::server::HttpError;

fn refused<T: std::fmt::Debug>(r: Result<T, HttpError>) -> (StatusCode, String) {
    let HttpError(status, _, message) = r.unwrap_err();
    (status, message)
}

pub(super) fn flow(name: &str) -> Value {
    json!({"definition": {"name": name, "description": "Mine.", "budget": {"run": {"requests": 400}}, "nodes": [
        {"id": "start", "kind": "start"},
        {"id": "fix", "kind": "worker", "worker": {"kind": "subagent", "profile": "implementer"}, "prompt": "Do {{input.goal}}"},
        {"id": "sub", "kind": "workflow", "workflow": "review-only", "goal": "{{nodes.fix.text}}"},
        {"id": "done", "kind": "end", "result": "ok"}
    ], "edges": [{"from": "start", "to": "fix"}, {"from": "fix", "to": "sub"}, {"from": "sub", "to": "done"}]}})
}

fn workflow(name: &str) -> Value {
    json!({"definition": {"name": name, "description": "d", "steps": [{"id": "plan", "role": "planner", "worker": {"kind": "subagent", "profile": "planner"}}]}})
}

#[tokio::test]
async fn a_flow_is_created_listed_read_replaced_and_deleted() {
    let (runs, dir) = rig().await;
    assert_eq!(runs.flows_json(), json!({"flows": [], "invalid": []}), "no folder yet");
    runs.create_flow(&flow("mine")).unwrap();
    let path = dir.path().join("flows/mine.yaml");
    let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions());
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(runs.flows_json()["flows"], json!([{"name": "mine", "description": "Mine.", "nodes": 4, "edges": 3, "budget": {"run": {"requests": 400}}}]));
    assert_eq!(serde_json::to_value(runs.flow("mine").unwrap()).unwrap()["nodes"], flow("mine")["definition"]["nodes"]);
    let mut changed = flow("mine");
    changed["definition"]["description"] = "New.".into();
    runs.replace_flow("mine", &changed).unwrap();
    assert_eq!(runs.flow("mine").unwrap().description, "New.");
    assert_eq!(refused(runs.replace_flow("mine", &flow("other"))).0, StatusCode::BAD_REQUEST, "a flow keeps its name");
    assert_eq!(refused(runs.replace_flow("other", &flow("other"))).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(runs.create_flow(&flow("mine"))).0, StatusCode::CONFLICT);
    runs.remove_flow("mine").unwrap();
    assert!(!path.exists());
    assert_eq!(refused(runs.remove_flow("mine")).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(runs.flow("mine")).0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_refused_save_says_the_sentence_and_writes_nothing_and_the_check_says_the_same() {
    let (runs, dir) = rig().await;
    let mut bad = flow("mine");
    bad["definition"]["nodes"][2]["workflow"] = "nope".into();
    let sentence = "node `sub`: there is no workflow `nope`";
    assert_eq!(refused(runs.create_flow(&bad)), (StatusCode::BAD_REQUEST, sentence.to_string()));
    assert_eq!(runs.check_flow("mine", &bad).unwrap().as_deref(), Some(sentence));
    assert_eq!(runs.check_flow("mine", &flow("mine")).unwrap(), None);
    assert!(runs.check_flow("other", &flow("mine")).unwrap().unwrap().contains("is not the name of this flow"));
    assert!(runs.check_flow("plan-only", &flow("plan-only")).unwrap().unwrap().contains("a workflow has the name"));
    assert!(!dir.path().join("flows").exists(), "nothing was written");
    for body in [json!({}), json!([]), json!({"definition": 1}), json!({"definition": flow("mine")["definition"], "autoApprove": true})] {
        assert_eq!(refused(runs.create_flow(&body)).0, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(refused(runs.check_flow("mine", &body)).0, StatusCode::BAD_REQUEST, "{body}");
    }
    let mut long = flow("mine");
    long["definition"]["nodes"][1]["prompt"] = "x".repeat(70_000).into();
    assert!(refused(runs.create_flow(&long)).1.contains("over 64 KB"));
}

#[tokio::test]
async fn no_name_leaves_the_folder_or_takes_a_kept_one() {
    let (runs, dir) = rig().await;
    std::fs::create_dir_all(dir.path().join("flows")).unwrap();
    std::fs::write(dir.path().join("secret.yaml"), "x").unwrap();
    for name in ["../secret", "map", "layouts", "node-kinds", ".hidden", "a/b", "A", ""] {
        assert_eq!(refused(runs.flow(name)).0, StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(refused(runs.create_flow(&flow(name))).0, StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(refused(runs.replace_flow(name, &flow(name))).0, StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(refused(runs.remove_flow(name)).0, StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(refused(runs.check_flow(name, &flow(name))).0, StatusCode::BAD_REQUEST, "{name}");
    }
    assert!(dir.path().join("secret.yaml").exists());
}

#[tokio::test]
async fn a_flow_and_a_workflow_never_share_a_name() {
    let (runs, dir) = rig().await;
    runs.create(&workflow("both")).unwrap();
    assert_eq!(refused(runs.create_flow(&flow("both"))).0, StatusCode::CONFLICT);
    assert_eq!(refused(runs.create_flow(&flow("plan-only"))).0, StatusCode::CONFLICT, "a shipped one");
    runs.create_flow(&flow("mine")).unwrap();
    assert!(refused(runs.create(&workflow("mine"))).1.contains("a flow has the name"));
    assert_eq!(refused(runs.duplicate("both", &json!({"name": "mine"}))).0, StatusCode::CONFLICT);
    runs.create_flow(&flow("both-copy")).unwrap();
    assert_eq!(runs.duplicate("both", &json!({})).unwrap().name, "both-copy-2", "a free name is free of flows too");
    // By hand: the workflow stays, the flow is listed with the reason and is no flow.
    std::fs::copy(dir.path().join("flows/mine.yaml"), dir.path().join("flows/both.yaml")).unwrap();
    let invalid = runs.flows_json()["invalid"].clone();
    assert_eq!(invalid, json!([{"file": "both.yaml", "reason": "a workflow has this name: a flow and a workflow never share one"}]));
    assert!(refused(runs.flow("both")).1.contains("a workflow has this name"));
    // A flow is not the workflow of a node.
    let mut nested = flow("outer");
    nested["definition"]["nodes"][2]["workflow"] = "mine".into();
    assert_eq!(refused(runs.create_flow(&nested)).1, "node `sub`: `mine` is a flow, and a flow runs only workflows");
}

#[tokio::test]
async fn only_yaml_files_directly_in_the_folder_are_read() {
    let (runs, dir) = rig().await;
    runs.create_flow(&flow("mine")).unwrap();
    let flows = dir.path().join("flows");
    std::fs::create_dir_all(flows.join("layouts")).unwrap();
    std::fs::write(flows.join("layouts/mine.yaml"), "x: 1").unwrap();
    std::fs::create_dir_all(flows.join("folder.yaml")).unwrap();
    std::fs::write(flows.join("mine.json"), "{}").unwrap();
    std::fs::write(flows.join(".draft.yaml"), "x").unwrap();
    std::fs::write(flows.join("broken.yaml"), "name: broken\nnodes: [").unwrap();
    std::fs::write(flows.join("map.yaml"), std::fs::read_to_string(flows.join("mine.yaml")).unwrap().replace("\"mine\"", "\"map\"")).unwrap();
    let (ok, invalid) = runs.flows();
    assert_eq!(ok.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["mine"]);
    assert_eq!(invalid.iter().map(|i| i.file.as_str()).collect::<Vec<_>>(), ["broken.yaml", "map.yaml"]);
    assert!(invalid[1].reason.contains("is kept for KAgent's own use"), "{}", invalid[1].reason);
    // A file that is not valid is deleted all the same.
    runs.remove_flow("broken").unwrap();
}
