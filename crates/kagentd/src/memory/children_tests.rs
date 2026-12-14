//! The owner's memory a subagent starts with (memory.md section 12.7): core and the project's map, under the project rule. The
//! security test is the REFUSAL: a subagent whose model a project's rule refuses gets no line of that project's map.

use std::sync::Arc;

use serde_json::json;

use super::super::rule_tests::{rig, LOCAL, REMOTE};
use super::super::testing::new;
use super::super::{map, MemoryType, NewMemory, ProviderGate, RecallScope, SaveMode};

/// A subagent's gating scope: only the brief's model decides, `project` left unset so the project's own map is gated by the model (as
/// `ChildMemorySource` builds it), not waved through as an own-project turn.
fn scope(model: &str) -> RecallScope {
    RecallScope { project: None, refs: vec![model.to_string()] }
}

#[tokio::test]
async fn a_subagent_block_carries_the_project_map_only_for_a_model_the_rule_allows() {
    let r = rig("", json!({"mode": "localOnly"})).await;
    r.hub.set_gate(Arc::new(ProviderGate(r.providers.clone())));
    r.put("acme-build", "acme builds with make release", Some(&r.acme));
    // A global memory (no project) is in every block whatever the model.
    r.hub
        .store()
        .save(&NewMemory { description: "how the owner likes answers".into(), ..new("short-answers", MemoryType::Feedback, "Keep them short.") }, None, SaveMode::Overwrite)
        .unwrap();

    // The local model the rule allows: the project's own map line is in the block, after the heading.
    let allowed = r.hub.subagent_map_block(Some(&r.acme), &scope(LOCAL), 0);
    assert!(allowed.contains(map::MAP_HEADING), "the block holds the map: {allowed}");
    assert!(allowed.contains("acme-build"), "a model the rule allows gets the project's map: {allowed}");
    assert!(allowed.contains("short-answers"), "the global map is always there: {allowed}");

    // The remote model the rule refuses: no line of the project's map; the global map still goes.
    let refused = r.hub.subagent_map_block(Some(&r.acme), &scope(REMOTE), 0);
    assert!(!refused.contains("acme-build"), "a model the rule refuses gets no project memory: {refused}");
    assert!(refused.contains("short-answers"), "the global map still goes to a refused model: {refused}");

    // Memory off: no block at all.
    r.settings.write().unwrap().patch(json!({"memory": {"enabled": false}})).unwrap();
    assert!(r.hub.subagent_map_block(Some(&r.acme), &scope(LOCAL), 0).is_empty(), "memory off: no block");
}
