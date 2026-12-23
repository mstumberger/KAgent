//! The history budget of every built-in (window, output limit) pair is what it was before the quarter-of-the-window clamp
//! (local-models.md section 13E.2): the clamp applies only where the old formula left no budget.
use kagent_core::context::{history_budget_tokens, CHARS_PER_TOKEN};

/// The formula as it was on master (e7e16d60).
fn old(context: usize, max_output: usize, system_chars: usize, tools_chars: usize) -> usize {
    (context * 9 / 10).saturating_sub(max_output + (system_chars + tools_chars) / CHARS_PER_TOKEN)
}

#[test]
fn every_builtin_pair_keeps_the_budget_it_had() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/providers.builtin.json")).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    let rules = doc["modelRules"].as_array().unwrap();
    // A rule that names one of the two takes the other from the catch-all (the first rule).
    let (base_window, base_output) = (rules[0]["config"]["contextWindow"].as_u64().unwrap(), rules[0]["config"]["maxOutputTokens"].as_u64().unwrap());
    let mut pairs = std::collections::BTreeSet::new();
    for r in rules {
        let c = &r["config"];
        if c.get("contextWindow").is_none() && c.get("maxOutputTokens").is_none() {
            continue;
        }
        pairs.insert((c["contextWindow"].as_u64().unwrap_or(base_window) as usize, c["maxOutputTokens"].as_u64().unwrap_or(base_output) as usize));
    }
    assert!(pairs.len() > 10, "{} pairs read", pairs.len());
    let mut positive = 0;
    for (window, output) in pairs {
        for (system, tools) in [(0, 0), (4_000, 60_000), (12_000, 90_000)] {
            let was = old(window, output, system, tools);
            if was > 0 {
                positive += 1;
                assert_eq!(history_budget_tokens(window, output, system, tools), was, "{window} / {output} / {system} / {tools}");
            } else {
                assert!(history_budget_tokens(window, output, system, tools) >= was);
            }
        }
    }
    assert!(positive > 10);
}
