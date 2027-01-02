//! The layouts of the canvas (flow-canvas.md section 10) over a temporary folder.

use axum::http::StatusCode;
use serde_json::{json, Value};

use super::tests::rig;
use crate::server::HttpError;

fn refused<T: std::fmt::Debug>(r: Result<T, HttpError>) -> (StatusCode, String) {
    let HttpError(status, _, message) = r.unwrap_err();
    (status, message)
}

fn one() -> Value {
    json!({"version": 1, "nodes": {"step:plan": {"x": 10.5, "y": -20}}})
}

fn own(name: &str) -> Value {
    json!({"definition": {"name": name, "description": "Mine.", "steps": [{"id": "wrap", "role": "orchestrator", "do": "summary"}]}})
}

fn shown(layout: super::layout::Layout) -> Value {
    serde_json::to_value(layout).unwrap()
}

#[tokio::test]
async fn a_layout_is_kept_beside_the_definitions_also_of_a_shipped_workflow_and_of_the_map() {
    let (runs, dir) = rig().await;
    assert_eq!(shown(runs.layout("plan-only").unwrap()), json!({"version": 1, "nodes": {}}), "no file: all automatic");
    runs.put_layout("plan-only", &one()).unwrap();
    assert_eq!(shown(runs.layout("plan-only").unwrap()), json!({"version": 1, "nodes": {"step:plan": {"x": 10.5, "y": -20.0}}}));
    let path = dir.path().join("flows/layouts/plan-only.json");
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
    assert!(!dir.path().join("workflows").exists(), "a layout is not a definition");
    assert_eq!(shown(runs.map_layout()), json!({"version": 1, "nodes": {}}));
    runs.put_map_layout(&json!({"version": 1, "nodes": {"w:plan-only": {"x": 1, "y": 2}}})).unwrap();
    assert!(dir.path().join("flows/layouts/.map.json").is_file());
    assert_eq!(runs.map_layout().nodes.len(), 1);
    // A file changed by hand that does not pass counts as none.
    std::fs::write(&path, "{\"version\":1,\"nodes\":{},\"colour\":1}").unwrap();
    assert!(runs.layout("plan-only").unwrap().nodes.is_empty());
}

#[tokio::test]
async fn a_bad_name_an_unknown_field_too_many_nodes_and_numbers_out_of_range_are_refused() {
    let (runs, dir) = rig().await;
    for name in ["../escape", ".map", "a.b", "A", ""] {
        assert_eq!(refused(runs.put_layout(name, &one())).0, StatusCode::BAD_REQUEST, "{name}");
        assert_eq!(refused(runs.layout(name)).0, StatusCode::BAD_REQUEST, "{name}");
    }
    assert_eq!(refused(runs.put_layout("ghost", &one())).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(runs.layout("ghost")).0, StatusCode::NOT_FOUND);
    let many: serde_json::Map<String, Value> = (0..201).map(|n| (format!("n{n}"), json!({"x": 0, "y": 0}))).collect();
    let long = "x".repeat(201);
    for (body, says) in [
        (json!({"version": 1, "nodes": {}, "zoom": 2}), "unknown field `zoom`"),
        (json!({"version": 1, "nodes": {"a": {"x": 0, "y": 0, "z": 0}}}), "unknown field `z`"),
        (json!({"version": 2, "nodes": {}}), "version: 1, not 2"),
        (json!({"version": 1}), "missing field `nodes`"),
        (json!({"version": 1, "nodes": many}), "at most 200, not 201"),
        (json!({"version": 1, "nodes": {"a": {"x": 100001, "y": 0}}}), "x and y are numbers"),
        (json!({"version": 1, "nodes": {"a": {"x": "1", "y": 0}}}), "invalid type"),
        (json!({"version": 1, "nodes": {"": {"x": 0, "y": 0}}}), "an id has 1 to 200"),
        (json!({"version": 1, "nodes": {long: {"x": 0, "y": 0}}}), "an id has 1 to 200"),
        (json!({"version": 1, "nodes": {"a\u{7}": {"x": 0, "y": 0}}}), "an id has 1 to 200"),
    ] {
        let (status, msg) = refused(runs.put_map_layout(&body));
        assert!(status == StatusCode::BAD_REQUEST && msg.contains(says), "{says}: {msg}");
    }
    assert!(!dir.path().join("flows").exists(), "a refused write leaves nothing");
}

#[tokio::test]
async fn delete_takes_the_layout_duplicate_copies_it_and_a_new_name_starts_clean() {
    let (runs, dir) = rig().await;
    let file = |name: &str| dir.path().join(format!("flows/layouts/{name}.json"));
    runs.put_layout("plan-only", &one()).unwrap();
    let copy = runs.duplicate("plan-only", &json!({"name": "mine"})).unwrap();
    assert_eq!(runs.layout(&copy.name).unwrap(), runs.layout("plan-only").unwrap());
    // A workflow without a layout (made before this, or never moved) duplicates without one.
    runs.duplicate("review-only", &json!({"name": "plain"})).unwrap();
    assert!(!file("plain").exists());
    runs.remove("mine").unwrap();
    assert!(!file("mine").exists() && file("plan-only").exists());
    std::fs::write(file("fresh"), std::fs::read(file("plan-only")).unwrap()).unwrap();
    runs.create(&own("fresh")).unwrap();
    assert!(!file("fresh").exists(), "a layout left under the name is not the new workflow's");
}

#[tokio::test]
async fn a_flow_keeps_places_under_its_name_and_they_go_with_it() {
    let (runs, dir) = rig().await;
    let flow = json!({"definition": {"name": "mine", "description": "Mine.", "nodes": [{"id": "start", "kind": "start"}, {"id": "end", "kind": "end", "result": "ok"}], "edges": [{"from": "start", "to": "end"}]}});
    let file = dir.path().join("flows/layouts/mine.json");
    assert_eq!(refused(runs.flow_layout("mine")).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(runs.put_flow_layout("mine", &one())).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(runs.put_flow_layout("../escape", &one())).0, StatusCode::BAD_REQUEST);
    assert!(!file.exists(), "a refused write leaves nothing");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, serde_json::to_vec(&one()).unwrap()).unwrap();
    runs.create_flow(&flow).unwrap();
    assert!(!file.exists(), "a layout left under the name is not the new flow's");
    assert_eq!(shown(runs.flow_layout("mine").unwrap()), json!({"version": 1, "nodes": {}}));
    runs.put_flow_layout("mine", &one()).unwrap();
    assert_eq!(runs.flow_layout("mine").unwrap().nodes.len(), 1);
    runs.remove_flow("mine").unwrap();
    assert!(!file.exists(), "the places go with the flow");
}
