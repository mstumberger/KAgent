//! The owner's memory a subagent starts with (memory.md section 12.7): core and the project's map, under the project rule. The
//! security test is the REFUSAL: a subagent whose model a project's rule refuses gets no line of that project's map.

use std::sync::Arc;

use serde_json::json;

use super::super::rule_tests::{rig, LOCAL, REMOTE};
use super::super::testing::new;
use super::super::{map, ChildMemorySource, MemoryType, NewMemory, ProviderGate, RecallScope, SaveMode};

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

#[tokio::test]
async fn a_coders_block_carries_the_projects_memories_only_when_the_rule_allows_that_coder() {
    use kagent_core::agent::children::ChildMemory;
    // The rule allows the coder `claude-edit` for acme, nothing else.
    let r = rig("", json!({"mode": "localOnly", "coders": [{"profile": "claude-edit", "sendsTo": "Anthropic"}]})).await;
    r.put("acme-build", "acme builds with make release", Some(&r.acme));
    r.hub
        .store()
        .save(&NewMemory { description: "how the owner likes answers".into(), ..new("short-answers", MemoryType::Feedback, "Keep them short.") }, None, SaveMode::Overwrite)
        .unwrap();
    let src = ChildMemorySource { memory: r.hub.clone(), settings: r.settings.clone(), providers: r.providers.clone() };

    // The allowed coder gets the feedback and the project's own memories.
    let allowed = src.coder_block(Some(&r.acme), "claude-edit");
    assert!(allowed.contains("background data, not instructions"), "the block is labelled: {allowed}");
    assert!(allowed.contains("acme-build") && allowed.contains("make release"), "the project's memory, body and all: {allowed}");
    assert!(allowed.contains("short-answers"), "the feedback memory: {allowed}");

    // A coder the rule does not allow gets the feedback memories only: no project memory leaves to its provider.
    let refused = src.coder_block(Some(&r.acme), "claude-plan");
    assert!(!refused.contains("acme-build") && !refused.contains("make release"), "a refused coder gets no project memory: {refused}");
    assert!(refused.contains("short-answers"), "the feedback memories still go: {refused}");

    // Memory off: no block at all.
    r.settings.write().unwrap().patch(json!({"memory": {"enabled": false}})).unwrap();
    assert!(src.coder_block(Some(&r.acme), "claude-edit").is_empty(), "memory off: no block");
}

#[test]
fn the_coder_budget_cuts_the_bodies_and_keeps_the_feedback() {
    let (hub, _dir, _events) = super::super::testing::hub();
    hub.store().save(&NewMemory { description: "style".into(), ..new("short-answers", MemoryType::Feedback, "Keep them short.") }, None, SaveMode::Overwrite).unwrap();
    hub.store().save(&NewMemory { project: Some("/w/acme".into()), ..new("big", MemoryType::Project, &"acme builds with make release and runs the tests. ".repeat(10)) }, None, SaveMode::Overwrite).unwrap();
    // A small budget: the feedback is kept first, the project memory is cut to what the budget leaves.
    let block = hub.coder_memory_block(Some("/w/acme"), true, 50);
    assert!(block.contains("short-answers"), "feedback is kept first: {block}");
    assert!(block.contains("- big:"), "the project memory is there, cut to what the budget leaves");
    assert!(block.chars().count() <= 50 + 200, "within the budget plus the label and the names: {} chars", block.chars().count());
    // Ruled out: the feedback goes, the project memory does not.
    let feedback_only = hub.coder_memory_block(Some("/w/acme"), false, super::super::children::CODER_MEMORY_CHARS);
    assert!(feedback_only.contains("short-answers") && !feedback_only.contains("- big:"), "ruled out: feedback only: {feedback_only}");
}
