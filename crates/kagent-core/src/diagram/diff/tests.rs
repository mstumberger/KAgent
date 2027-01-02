//! Tests of diagrams.md section 13.5: every case of the fixture that the page's check reads too.

use serde::Deserialize;
use serde_json::{json, Value};

use super::Change;
use crate::diagram::{check, Body};

#[derive(Deserialize)]
struct Case {
    name: String,
    before: Value,
    after: Value,
    changes: Vec<Change>,
}

const FIXTURE: &str = include_str!("../../../../../scripts/fixtures/diagram-diff.json");

fn flow(v: &Value) -> Body {
    let input = json!({"title": "t", "type": "flow", "evidence": "illustrative", "nodes": v["nodes"], "edges": v["edges"]});
    check(&input).unwrap_or_else(|e| panic!("{e}")).body
}

#[test]
fn every_case_of_the_shared_fixture() {
    let cases: Vec<Case> = serde_json::from_str(FIXTURE).unwrap();
    assert!(cases.len() >= 7);
    for case in cases {
        let (Body::Flow { nodes: a, edges: b }, Body::Flow { nodes: c, edges: d }) = (flow(&case.before), flow(&case.after)) else { panic!("not flows") };
        assert_eq!(super::diff((&a, &b), (&c, &d)), case.changes, "{}", case.name);
    }
}
