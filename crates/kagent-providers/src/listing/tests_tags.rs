//! The tags of a plain list (models.md section 14.0): what is kept of them, what a fetch does with them, and that they change nothing else.

use serde_json::{json, Value};

use super::{parse, Source};
use crate::config::{ApiConfig, ModelEntry, ProviderEntry};
use crate::discovery::merge_models;

fn list(entry: Value) -> Value {
    json!({"object": "list", "data": [entry]})
}

fn tags(value: Value) -> Vec<String> {
    parse(Source::Plain, &list(json!({"id": "m", "tags": value}))).remove(0).tags
}

fn provider(models: Vec<ModelEntry>) -> ProviderEntry {
    ProviderEntry { id: "p".into(), name: "P".into(), template_id: String::new(), enabled: true, api: ApiConfig::default(), api_key: String::new(), api_key_ref: None, models, models_fetched_at: None, last_error: String::new(), caching: None, machine: None }
}

fn fetched(rows: Vec<ModelEntry>, entry: Value) -> Vec<ModelEntry> {
    merge_models(&provider(rows), parse(Source::Plain, &list(entry))).models
}

#[test]
fn the_tags_of_an_entry_are_read() {
    // As measured 2026-12-28 on the owner's router: `tags` of an entry of `GET /models`, `[]` without a preset line.
    assert_eq!(tags(json!(["red-team", "uncensored"])), ["red-team", "uncensored"]);
    assert!(tags(json!([])).is_empty());
    assert!(parse(Source::Plain, &list(json!({"id": "m"}))).remove(0).tags.is_empty());
}

#[test]
fn only_short_plain_words_are_kept() {
    for other in [json!("red-team"), json!({"red-team": true}), json!(7), json!(null)] {
        assert!(tags(other.clone()).is_empty(), "{other}");
    }
    assert_eq!(tags(json!([1, null, true, ["a"], {"b": 1}, "ok"])), ["ok"], "a value that is no string");
    assert_eq!(tags(json!(["Red-Team", "a_1"])), ["red-team", "a_1"], "lower-cased");
    let long = "a".repeat(24);
    assert_eq!(tags(json!([long, "b".repeat(25), ""])), [long.as_str()], "1 to 24 characters");
    assert!(tags(json!(["a b", " a", "a.b", "<b>x</b>", "a\n", "č", "\u{212a}"])).is_empty(), "odd characters");
    let many: Vec<String> = (0..12).map(|n| format!("t{n}")).collect();
    assert_eq!(tags(json!(many)), many[..8], "at most 8");
    assert_eq!(tags(json!(["a", "A", "b", "a"])), ["a", "b"], "a duplicate once");
}

#[test]
fn a_tag_changes_nothing_else_of_a_row() {
    let decides = json!({"output_modalities": ["decisions"]});
    for extra in [json!({}), json!({"architecture": decides})] {
        let mut plain = json!({"id": "m"});
        plain.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let mut tagged = plain.clone();
        tagged["tags"] = json!(["red-team", "uncensored", "embedding", "decision"]);
        let mut with = fetched(vec![], tagged.clone());
        assert_eq!(with[0].tags.listed.len(), 4);
        with[0].tags.listed.clear();
        assert_eq!(with, fetched(vec![], plain.clone()), "a new row: the same roles, details and capabilities");
        let mut again = fetched(fetched(vec![], plain.clone()), tagged);
        again[0].tags.listed.clear();
        assert_eq!(again, fetched(fetched(vec![], plain.clone()), plain), "a row that was there");
    }
}

#[test]
fn a_fetch_replaces_the_tags() {
    let rows = fetched(vec![], json!({"id": "m", "tags": ["red-team", "uncensored"]}));
    assert_eq!(rows[0].tags.listed, ["red-team", "uncensored"]);
    let rows = fetched(rows, json!({"id": "m", "tags": ["security"]}));
    assert_eq!(rows[0].tags.listed, ["security"]);
    let rows = fetched(rows, json!({"id": "m", "tags": []}));
    assert!(rows[0].tags.listed.is_empty());
}

#[test]
fn the_stored_row_leaves_an_empty_list_out() {
    let row = fetched(vec![], json!({"id": "m", "tags": []})).remove(0);
    assert!(serde_json::to_value(&row).unwrap().get("tags").is_none());
    let row = fetched(vec![], json!({"id": "m", "tags": ["security"]})).remove(0);
    let written = serde_json::to_value(&row).unwrap();
    assert_eq!(written["tags"], json!(["security"]));
    assert_eq!(serde_json::from_value::<ModelEntry>(written).unwrap(), row);
}
