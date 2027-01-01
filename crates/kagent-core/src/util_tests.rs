//! Unit tests of the small helpers (moved from util.rs).

use super::*;
use serde_json::json;

#[test]
fn speakable_reads_markdown_as_sentences() {
    assert_eq!(speakable("You are running kernel version 7.0.0-44-generic. This version was compiled on a build host named `lcy02-amd64-068`.", 800), "You are running kernel version 7.0.0-44-generic. This version was compiled on a build host named lcy02-amd64-068.");
    let md = "## Result\n\n- **CPU**: *idle* at `42` C\n- _RAM_ used: 3.1 GB\n\nSee [the docs](https://docs.example.com/x).\n> quoted ~~old~~ note\n1. first\n2) second\n";
    assert_eq!(speakable(md, 800), "Result CPU: idle at 42 C; RAM used: 3.1 GB See the docs. quoted old note first; second");
    assert_eq!(speakable("Set `max_output_tokens` to 2_048 and keep snake_case.", 800), "Set max_output_tokens to 2_048 and keep snake_case.");
    assert_eq!(speakable("Go to <https://example.com/a> or write to <a@b.cc>.", 800), "Go to or write to <a@b.cc>.");
}

#[test]
fn speakable_joins_a_table_with_commas() {
    let table = "Status:\n\n| Service | State |\n|---------|-------|\n| docker | running |\n| podman | stopped |\n\nDone.";
    assert_eq!(speakable(table, 800), "Status: Service, State; docker, running; podman, stopped Done.");
}

#[test]
fn speakable_replaces_code_and_directives() {
    assert_eq!(speakable("Run this:\n```bash\nsudo apt update\n```\nThen reboot.", 800), "Run this: The code is on screen. Then reboot.");
    assert_eq!(speakable("Before.\n::widget{id=\"s/1\"}\nAfter anything else?", 800), "Before. After anything else?");
    assert_eq!(speakable("Before.\n::diagram{id=\"s/3\"}\nAfter.", 800), "Before. After.");
    assert_eq!(speakable("::widget{id=\"s/2\"\n  title=\"x\"}\nDone.", 800), "Done.");
    assert_eq!(speakable("::not a directive", 800), "::not a directive");
}

#[test]
fn speakable_cuts_a_long_text_on_a_sentence_boundary() {
    let sentence = "The quick brown fox jumps over the lazy dog again and again. ";
    let long = sentence.repeat(20);
    let out = speakable(&long, 200);
    assert!(out.ends_with(" More is on screen."), "{out}");
    assert!(out.chars().count() <= 200, "{} chars", out.chars().count());
    assert_eq!(out.trim_end_matches(" More is on screen."), sentence.repeat(2).trim_end());
    // No sentence end in the window: the cut is a word end.
    let words = "abc ".repeat(100);
    let out = speakable(&words, 50);
    assert!(out.chars().count() <= 50 && out.ends_with("abc More is on screen."), "{out}");
    assert_eq!(speakable("3.5 GB free.", 100), "3.5 GB free.");
}

#[test]
fn truncation_respects_char_boundaries() {
    assert_eq!(truncate_str("čžš", 3), "č");
    let out = budget_output(&"a".repeat(1000), 300);
    assert!(out.contains("bytes omitted"));
    assert!(out.len() < 400);
}

#[test]
fn schema_checks_required_and_types() {
    let schema = json!({"type":"object","required":["pid"],
        "properties":{"pid":{"type":"integer"},"signal":{"type":"string","enum":["TERM","KILL"]}}});
    assert!(validate_schema(&schema, &json!({"pid": 1})).is_empty());
    assert_eq!(validate_schema(&schema, &json!({})).len(), 1);
    assert_eq!(validate_schema(&schema, &json!({"pid": 1, "signal": "X"})).len(), 1);
}

#[test]
fn normalization_coerces_strings() {
    let schema = json!({"type":"object","properties":{"pid":{"type":"integer"},"all":{"type":"boolean"}}});
    let v = normalize_input(&schema, json!("{\"pid\":\"42\",\"all\":\"true\"}"));
    assert_eq!(v, json!({"pid":42,"all":true}));
}
