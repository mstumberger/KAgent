//! Tests of diagrams.md sections 9.1 and 9.7: every limit at its edge, each refusal's text, the stored form.

use crate::diagram::{check, Body, Diagram, MAX_INPUT_BYTES};
use serde_json::{json, Value};

fn flow(nodes: Value, edges: Value) -> Value {
    json!({"title": "Deploy", "type": "flow", "evidence": "illustrative", "nodes": nodes, "edges": edges})
}

fn node(id: &str) -> Value {
    json!({"id": id, "label": id})
}

fn two(edges: Value) -> Value {
    flow(json!([node("a"), node("b")]), edges)
}

fn many(n: usize) -> Value {
    Value::Array((0..n).map(|i| node(&format!("n{i}"))).collect())
}

fn grouped(n: usize) -> Value {
    Value::Array((0..n).map(|i| json!({"id": format!("n{i}"), "label": "x", "group": format!("g{i}")})).collect())
}

fn ok(v: &Value) -> Diagram {
    check(v).unwrap_or_else(|e| panic!("{e}"))
}

fn refused(v: &Value) -> String {
    check(v).expect_err("must be refused")
}

fn lines(v: &Value) -> Vec<String> {
    refused(v).lines().filter(|l| l.starts_with("- ")).map(|l| l[2..].to_string()).collect()
}

fn text_of(n: usize) -> String {
    "x".repeat(n)
}

#[test]
fn a_flow_is_stored_with_its_defaults() {
    let d = ok(&flow(
        json!([{"id": "a", "label": "A"}, {"id": "b", "label": "B", "sub": "s", "kind": "store", "group": "Data", "x": null}]),
        json!([{"from": "a", "to": "b"}, {"from": "b", "to": "a", "label": "again", "kind": "back"}]),
    ));
    assert_eq!(
        serde_json::to_value(&d).unwrap(),
        json!({"version": 1, "title": "Deploy", "type": "flow", "evidence": "illustrative",
            "nodes": [{"id": "a", "label": "A", "kind": "step"}, {"id": "b", "label": "B", "sub": "s", "kind": "store", "group": "Data"}],
            "edges": [{"from": "a", "to": "b", "kind": "normal"}, {"from": "b", "to": "a", "label": "again", "kind": "back"}]})
    );
}

#[test]
fn every_kind_is_taken_and_stored_by_its_word() {
    for kind in ["step", "start", "decision", "service", "store", "external", "wait", "ok", "fail"] {
        let d = ok(&flow(json!([{"id": "a", "label": "A", "kind": kind}]), json!([])));
        assert_eq!(serde_json::to_value(&d).unwrap()["nodes"][0]["kind"], kind);
    }
    for kind in ["normal", "async", "back", "fail"] {
        let d = ok(&two(json!([{"from": "a", "to": "b", "kind": kind}])));
        assert_eq!(serde_json::to_value(&d).unwrap()["edges"][0]["kind"], kind);
    }
    assert_eq!(
        lines(&flow(json!([{"id": "a", "label": "A", "kind": "box"}]), json!([]))),
        ["nodes[0].kind: \"box\" is not allowed; one of: step, start, decision, service, store, external, wait, ok, fail"]
    );
    assert_eq!(lines(&two(json!([{"from": "a", "to": "b", "kind": "call"}]))), ["edges[0].kind: \"call\" is not allowed; one of: normal, async, back, fail"]);
}

#[test]
fn edges_may_be_none_or_left_out() {
    let mut v = flow(many(1), json!([]));
    ok(&v);
    v.as_object_mut().unwrap().remove("edges");
    assert_eq!(serde_json::to_value(ok(&v)).unwrap()["edges"], json!([]));
    v["edges"] = Value::Null;
    ok(&v);
}

#[test]
fn the_limits_of_nodes_edges_and_groups() {
    for (n, good) in [(0, false), (1, true), (40, true), (41, false)] {
        let v = flow(many(n), json!([]));
        assert_eq!(check(&v).is_ok(), good, "{n} nodes: {:?}", check(&v).err());
    }
    assert_eq!(lines(&flow(many(41), json!([]))), ["nodes: 41 items, from 1 to 40"]);
    let edge = json!({"from": "a", "to": "b"});
    ok(&two(Value::Array(vec![edge.clone(); 60])));
    assert_eq!(lines(&two(Value::Array(vec![edge; 61]))), ["edges: 61 items, from 0 to 60"]);
    ok(&flow(grouped(8), json!([])));
    assert_eq!(
        lines(&flow(grouped(9), json!([]))),
        ["nodes[8].group: \"g8\" is group 9, at most 8 different ones; groups: \"g0\", \"g1\", \"g2\", \"g3\", \"g4\", \"g5\", \"g6\", \"g7\""]
    );
    // Many nodes of the same eight groups are fine; a ninth is named once.
    let mut nodes: Vec<Value> = (0..20).map(|i| json!({"id": format!("n{i}"), "label": "x", "group": format!("g{}", i % 8)})).collect();
    ok(&flow(json!(nodes), json!([])));
    nodes.extend([json!({"id": "y", "label": "x", "group": "new"}), json!({"id": "z", "label": "x", "group": "new"})]);
    assert_eq!(lines(&flow(json!(nodes), json!([]))).len(), 1);
}

#[test]
fn the_limits_of_the_texts() {
    let at = |id: usize, label: usize, sub: usize, group: usize, edge: usize| {
        flow(
            json!([{"id": text_of(id), "label": text_of(label), "sub": text_of(sub), "group": text_of(group)}]),
            json!([{"from": text_of(id), "to": text_of(id), "label": text_of(edge)}]),
        )
    };
    ok(&at(40, 60, 40, 40, 60));
    assert!(refused(&at(41, 60, 40, 40, 60)).contains("nodes[0].id:"));
    assert_eq!(lines(&at(40, 61, 40, 40, 60)), ["nodes[0].label: 61 characters, at most 60"]);
    assert_eq!(lines(&at(40, 60, 41, 40, 60)), ["nodes[0].sub: 41 characters, at most 40"]);
    assert_eq!(lines(&at(40, 60, 40, 41, 60)), ["nodes[0].group: 41 characters, at most 40"]);
    assert_eq!(lines(&at(40, 60, 40, 40, 61)), ["edges[0].label: 61 characters, at most 60"]);
    assert_eq!(lines(&two(json!([{"from": "a", "to": "b", "label": ""}]))), ["edges[0].label: is empty, 1 to 60 characters"]);
    assert_eq!(lines(&flow(json!([{"id": "a", "label": "A", "group": " "}]), json!([]))), ["nodes[0].group: is empty, 1 to 40 characters"]);
    assert!(lines(&flow(json!([{"id": "a", "label": "A", "group": "x\u{202e}"}]), json!([])))[0].contains("text-direction override"));
}

#[test]
fn ids_references_and_loops() {
    assert_eq!(lines(&flow(json!([node("a"), node("a")]), json!([]))), ["nodes[1].id: \"a\" is used twice; every id is its own"]);
    assert_eq!(lines(&two(json!([{"from": "a", "to": "c"}]))), ["edges[0].to: \"c\" is not a node; nodes: a, b"]);
    assert_eq!(lines(&two(json!([{"label": "x"}]))), ["edges[0].from: required, the id of a node", "edges[0].to: required, the id of a node"]);
    assert_eq!(lines(&two(json!([{"from": 1, "to": "b"}]))), ["edges[0].from: this value is not a node; nodes: a, b"]);
    // Several arrows between two nodes, and one from a node to itself, are fine.
    ok(&two(json!([{"from": "a", "to": "b"}, {"from": "a", "to": "b"}, {"from": "b", "to": "a"}, {"from": "a", "to": "a"}, {"from": "b", "to": "b"}])));
    assert_eq!(
        lines(&two(json!([{"from": "a", "to": "a"}, {"from": "a", "to": "a", "kind": "back"}]))),
        ["edges[1]: a second arrow from \"a\" to itself; at most one per node"]
    );
    // A node refused for its label is still a node: its arrows are not refused too.
    assert_eq!(lines(&flow(json!([{"id": "a"}]), json!([{"from": "a", "to": "a"}]))), ["nodes[0].label: required, 1 to 60 characters"]);
    // A refusal lists no more ids than a diagram can hold.
    let out = refused(&flow(many(100), json!([{"from": "n0", "to": "zz"}])));
    assert!(out.contains("n39\n") && !out.contains("n40"), "{out}");
}

#[test]
fn several_problems_at_once_and_unknown_fields() {
    let v = flow(
        json!([{"id": "a", "label": "A", "colour": 1}, {"id": "a", "label": "B"}]),
        json!([{"from": "a", "to": "q", "width": 2}, "x"]),
    );
    assert_eq!(
        lines(&v),
        [
            "nodes[0].colour: unknown field; known: id, label, sub, kind, group",
            "nodes[1].id: \"a\" is used twice; every id is its own",
            "edges[0].width: unknown field; known: from, to, label, kind",
            "edges[0].to: \"q\" is not a node; nodes: a, a",
            "edges[1]: must be an object with from, to, label, kind",
        ]
    );
    let mut other = two(json!([]));
    other["actors"] = json!([]);
    other["unit"] = json!("ms");
    let got = lines(&other);
    assert!(got.contains(&"actors: belongs to a sequence; this is a flow (nodes, edges)".to_string()), "{got:?}");
    assert!(got.contains(&"unit: belongs to a waterfall; this is a flow (nodes, edges)".to_string()), "{got:?}");
    let seq = json!({"title": "t", "type": "sequence", "evidence": "measured", "nodes": [], "actors": [node("a"), node("b")], "messages": [{"from": "a", "to": "b", "label": "l"}]});
    assert_eq!(lines(&seq), ["nodes: belongs to a flow; this is a sequence (actors, messages)"]);
}

#[test]
fn a_list_sent_as_a_json_text_is_checked_the_same() {
    let d = ok(&flow(json!(r#"[{"id":"a","label":"A"},{"id":"b","label":"B"}]"#), json!(r#"[{"from":"a","to":"b"}]"#)));
    assert!(matches!(&d.body, Body::Flow { nodes, edges } if nodes.len() == 2 && edges.len() == 1));
    assert_eq!(lines(&two(json!("nope"))), ["edges: must be a list, or a JSON text holding one"]);
    assert_eq!(lines(&flow(json!(7), json!([]))), ["nodes: must be a list, or a JSON text holding one"]);
    let mut none = two(json!([]));
    none.as_object_mut().unwrap().remove("nodes");
    assert_eq!(lines(&none), ["nodes: required, a list of 1 to 40"]);
}

#[test]
fn hostile_markup_is_kept_as_text() {
    let said = "</svg><script>alert(1)</script> \"&\" <img onerror=x>";
    let d = ok(&flow(json!([{"id": "a", "label": said, "group": "<b>"}]), json!([{"from": "a", "to": "a", "label": said}])));
    let back = serde_json::to_value(&d).unwrap();
    assert_eq!(back["nodes"][0]["label"], said);
    assert_eq!(back["nodes"][0]["group"], "<b>");
    assert_eq!(back["edges"][0]["label"], said);
}

#[test]
fn the_largest_flow_fits_the_input_limit() {
    let id = |i: usize| format!("{i:0>40}");
    let nodes: Vec<Value> =
        (0..40).map(|i| json!({"id": id(i), "label": "č".repeat(60), "sub": "č".repeat(40), "kind": "external", "group": format!("{}{}", "č".repeat(39), i % 8)})).collect();
    let edges: Vec<Value> = (0..60).map(|i| json!({"from": id(i % 40), "to": id((i + 1) % 40), "label": "č".repeat(60), "kind": "normal"})).collect();
    let v = flow(json!(nodes), json!(edges));
    assert!(serde_json::to_string(&v).unwrap().len() <= MAX_INPUT_BYTES);
    ok(&v);
}
