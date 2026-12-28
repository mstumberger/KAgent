//! A decision model in a plain list (decision.md sections 2 and 7): what marks it, what does not, and what a fetch does to a row that
//! is there already.

use serde_json::{json, Value};

use super::{parse, Fetched, Source};
use crate::capabilities::{CapabilitiesPatch, Medium};
use crate::config::{ApiConfig, ModelEntry, ProviderEntry};
use crate::discovery::merge_models;

/// Recorded 2026-12-27 on the owner's router: the `architecture` of the entry in `GET /models`.
fn recorded() -> Value {
    json!({"input_modalities": ["text"], "output_modalities": ["decisions"]})
}

fn list(architecture: Option<Value>) -> Vec<Fetched> {
    let mut entry = json!({"id": "nemotron-decision-8b", "object": "model"});
    if let Some(a) = architecture {
        entry["architecture"] = a;
    }
    parse(Source::Plain, &json!({"object": "list", "data": [{"id": "qwen", "object": "model"}, entry]}))
}

fn provider(models: Vec<ModelEntry>) -> ProviderEntry {
    ProviderEntry { id: "p".into(), name: "P".into(), template_id: String::new(), enabled: true, api: ApiConfig::default(), api_key: String::new(), api_key_ref: None, models, models_fetched_at: None, last_error: String::new(), caching: None, machine: None }
}

/// The rows of a first fetch.
fn rows(architecture: Option<Value>) -> Vec<ModelEntry> {
    merge_models(&provider(vec![]), list(architecture)).models
}

#[test]
fn the_recorded_entry_is_a_decision_model_with_that_one_role() {
    assert_eq!(list(Some(recorded()))[1].roles(), Some(vec!["decision".to_string()]));
    let rows = rows(Some(recorded()));
    let d = &rows[1];
    assert_eq!((d.details.as_ref().unwrap().kind.as_str(), d.roles.clone(), d.enabled), ("decision", vec!["decision".to_string()], false));
    assert!(d.is_decision() && d.decides() && !d.answers_chat());
    assert_eq!((rows[0].details.clone(), rows[0].roles.clone()), (None, vec!["chat".to_string()]), "its neighbour is untouched");
    // Membership: a word KAgent does not know and another field beside it are tolerated.
    let more = json!({"input_modalities": ["text"], "output_modalities": ["scores", "decisions"], "tokenizer": 7});
    assert!(self::rows(Some(more))[1].decides());
}

#[test]
fn anything_else_in_the_list_is_the_result_of_before() {
    let before = list(None);
    assert_eq!(before, vec![Fetched::id("qwen"), Fetched::id("nemotron-decision-8b")]);
    for other in [
        json!({"input_modalities": ["text"], "output_modalities": ["text"]}),
        json!({"output_modalities": ["decision", "Decisions"]}),
        json!({"output_modalities": "decisions"}),
        json!({"output_modalities": {"decisions": true}}),
        json!({"output_modalities": [["decisions"]]}),
        json!({"input_modalities": ["decisions"]}),
        json!("decisions"),
        json!(null),
    ] {
        assert_eq!(list(Some(other.clone())), before, "{other}");
    }
}

#[test]
fn a_fetch_corrects_a_chat_row_and_leaves_a_pinned_one_alone() {
    let mut old = rows(None);
    old.iter_mut().for_each(|m| m.enabled = true);
    assert_eq!(old[1].roles, ["chat"]);
    let fixed = merge_models(&provider(old.clone()), list(Some(recorded()))).models;
    assert_eq!((fixed[1].roles.clone(), fixed[1].enabled), (vec!["decision".to_string()], true), "corrected, and still on");

    old[1].roles_pinned = true;
    let kept = merge_models(&provider(old), list(Some(recorded()))).models;
    assert_eq!((kept[1].roles.clone(), kept[1].roles_pinned), (vec!["chat".to_string()], true), "the owner's roles stay");
    assert!(kept[1].is_decision() && !kept[1].answers_chat(), "but the kind says what it is, and it is not asked to chat");
}

#[test]
fn neither_the_id_nor_the_dialog_gives_a_decision_model_another_job() {
    for id in ["some-chat-model", "gemini-live-decision", "flux-image-decision", "lyria-decision", "veo-decision"] {
        let mut m = rows(Some(recorded())).remove(1);
        m.id = id.into();
        m.refresh_roles();
        assert_eq!(m.roles, ["decision"], "{id}");
        m.capabilities = CapabilitiesPatch { output: Some(Medium::ALL.to_vec()), ..Default::default() };
        m.refresh_roles();
        assert_eq!(m.roles, ["decision"], "{id}, with every kind switched on");
        assert!(!m.makes_images() && !m.makes_video() && !m.makes_music(), "{id}");
    }
}
