//! What is removed by where it stands (workflows.md section 33.4): after a flag, under a key that names a secret, and the short id rule.

use serde_json::{json, Value};

use super::super::scrub::Scrubber;

/// Made up; shaped like a commit id.
const HEX: &str = "0123456789abcdef0123456789abcdef01234567";

fn exported(value: Value, secrets: Vec<String>) -> Value {
    serde_json::from_slice(Scrubber::new(None, secrets).json(value).unwrap().bytes()).unwrap()
}

fn plain(value: Value) -> Value {
    exported(value, Vec::new())
}

#[test]
fn a_secret_split_over_array_elements_is_removed() {
    let out = plain(json!({"argv": ["deploy", "--password", "pw42", "--ssh-key=k42", "-token", "t42", "--verbose", "x"]}));
    assert_eq!(out["argv"], json!(["deploy", "--password", "[removed]", "--ssh-key=[removed]", "-token", "[removed]", "--verbose", "x"]));
    let out = plain(json!({"tokens": ["t42", {"value": "t43"}], "secrets": [["s42"]]}));
    assert_eq!(out, json!({"tokens": ["[removed]", {"value": "[removed]"}], "secrets": [["[removed]"]]}));
}

#[test]
fn under_a_secrets_name_every_value_goes_and_counts_of_tokens_stay() {
    let out = plain(json!({"password": 4242, "apiKey": {"live": true, "none": null, "empty": ""}, "usage": {"inputTokens": 1200, "outputTokens": 30}}));
    assert_eq!(out, json!({"password": "[removed]", "apiKey": {"live": "[removed]", "none": null, "empty": ""}, "usage": {"inputTokens": 1200, "outputTokens": 30}}));
}

#[test]
fn an_id_is_cut_short_only_when_it_is_hex_and_nothing_known() {
    assert_eq!(plain(json!({"hash": HEX}))["hash"], "0123456789ab");
    let not_hex = HEX.replace('0', "z");
    assert_eq!(plain(json!({"hash": not_hex.clone(), "commit": not_hex}))["hash"], "[removed]");
    let out = exported(json!({"hash": HEX, "definitionHash": HEX, "tail": format!("key {HEX}!")}), vec![HEX.to_string()]);
    assert_eq!(out, json!({"hash": "[removed]", "definitionHash": "[removed]", "tail": "key [removed]!"}), "a known secret is not shortened");
}

#[test]
fn a_known_value_is_removed_wherever_it_stands() {
    // The key that signs the pins, as a value the patterns would leave alone.
    let key = "pin-key-zq9".to_string();
    let out = exported(json!({"a": [format!("x {key} y")], key.clone(): 1}), vec![key.clone()]);
    assert_eq!(out, json!({"a": ["x [removed] y"], "[removed]": 1}));
}

#[tokio::test]
async fn the_home_folder_the_baseline_and_the_devices_name_are_in_no_file() {
    let mut rig = super::rig("in /home/login-planted/Projects/x").await;
    rig.run.tasks[0].baseline = Some(serde_json::from_value(json!({"head": "h", "entries": {"BASELINE-FILE": "0"}})).unwrap());
    rig.run.started_by = Some(serde_json::from_value(json!({"device": "dev-1", "name": "PHONE-NAME", "remoteSession": null})).unwrap());
    rig.run.words = vec![serde_json::from_value(json!({"device": "dev-2", "name": "WRITER-NAME", "remoteSession": null})).unwrap()];
    let (files, _) = rig.files().await;
    let all: String = files.values().cloned().collect();
    for gone in ["login-planted", "BASELINE-FILE", "PHONE-NAME", "WRITER-NAME"] {
        assert!(!all.contains(gone), "{gone}");
    }
    assert!(all.contains("in ~/Projects/x") && files["run.json"].contains("dev-1") && files["run.json"].contains("dev-2"), "the rest of the path and of the device stays");
}
