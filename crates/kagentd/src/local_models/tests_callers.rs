//! The daemon's own callers of a model of KAgent's router (local-models.md sections 13C.2 and 13C.3): screen watch and the markets reader
//! go through the provider layer to the fake router of stage A (in this process; no real llama-server, no screen, no feed). Security work:
//! a frame goes only to a local model, checked at the look itself.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::router::Hook;
use super::tests_router::{put_model, router_rig, STAYS};
use crate::markets::classify::ModelPort;
use crate::screen_watch::vision::{self, Api};

fn rows(list: &[(&str, &[&str])]) -> Vec<kagent_providers::store::RouterModel> {
    list.iter().map(|(id, roles)| kagent_providers::store::RouterModel { id: id.to_string(), roles: roles.iter().map(|r| r.to_string()).collect(), context: 8192 }).collect()
}

/// The chat bodies the fake router got, with the image parts' base64 only counted.
fn images_in(body: &Value) -> usize {
    body["messages"].as_array().unwrap().iter().filter_map(|m| m["content"].as_array()).flatten().filter(|p| p["type"] == "image_url").count()
}

#[tokio::test]
async fn a_look_at_a_router_model_is_one_request_with_the_frame_and_the_schema_and_its_answer_is_read() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["eyes"], Duration::ZERO).await;
    put_model(&r, "x/eyes.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.providers.put_kagent_router(&rows(&[("eyes", &["chat", "vision"])])).unwrap();
    fake.reply(r#"{"met": true, "note": "the build finished", "confidence": 0.9}"#);
    // No setting and no Ollama model: the router's vision row is picked.
    let m = vision::local_model(&r.providers, &r.settings, &r.lm).await.unwrap();
    assert_eq!(m.api, Api::KagentRouter { model_ref: "local::eyes".into() });
    assert_eq!(m.base, "http://127.0.0.1:0/v1", "nothing live is kept with the watch");
    let said = vision::look_router(&r.providers, "local::eyes", b"\xff\xd8jpeg", "the build finishes", &CancellationToken::new()).await.unwrap();
    let look = crate::screen_watch::look::parse_reply(&said).expect("the answer is read as the look's JSON");
    assert!(look.met && look.note == "the build finished", "{look:?}");
    let bodies = fake.bodies();
    assert_eq!(bodies.len(), 1, "one request per look");
    let b = &bodies[0];
    assert_eq!((b["model"].as_str(), images_in(b)), (Some("eyes"), 1), "{b}");
    assert!(b.to_string().contains("data:image/jpeg;base64,"), "the frame as a data URL part");
    assert_eq!(b["response_format"]["json_schema"]["schema"], vision::look_schema(), "the answer follows the schema");
    assert!(b.get("num_ctx").is_none() && b.get("options").is_none() && b.get("keep_alive").is_none(), "no Ollama field: {b}");
    let key = r.lm.router_access().unwrap().key;
    assert!(fake.seen().iter().any(|(w, k)| w == "POST /v1/chat/completions" && *k == key), "reached with the live key");
    assert_eq!(r.lm.router.st.lock().unwrap().in_flight, 0);
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_frame_never_goes_to_a_model_that_is_not_local_checked_at_the_look() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["eyes"], Duration::ZERO).await;
    put_model(&r, "x/eyes.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    let p = r.providers.put_kagent_router(&rows(&[("eyes", &["vision"])])).unwrap();
    // The same ref, now a router at an address that is not this machine and not ticked as the owner's (a discard-only address, so
    // even a broken guard would send nothing to a real host).
    r.providers.update(&p.id, |p| {
        p.machine = None;
        p.api.base_url = "http://[100::1]:9/v1".into();
    }).unwrap();
    let e = vision::look_router(&r.providers, "local::eyes", b"jpeg", "a goal", &CancellationToken::new()).await.unwrap_err();
    assert_eq!(e, "Screen watch sends frames to a local model only: local::eyes is not local");
    let e = vision::look_router(&r.providers, "nobody::eyes", b"jpeg", "a goal", &CancellationToken::new()).await.unwrap_err();
    assert!(e.ends_with("nobody::eyes is not local"), "{e}");
    assert!(fake.bodies().is_empty() && fake.seen().is_empty(), "nothing was sent: {:?}", fake.seen());
}

#[tokio::test]
async fn the_markets_reader_asks_the_smallest_router_chat_model_with_the_schema_and_never_an_embedding_model() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["big", "small", "vectors"], Duration::ZERO).await;
    let big = put_model(&r, "a/big.gguf");
    std::fs::OpenOptions::new().write(true).open(&big).unwrap().set_len(4 << 20).unwrap();
    put_model(&r, "b/small.gguf");
    put_model(&r, "c/vectors.gguf");
    std::fs::OpenOptions::new().write(true).open(r.lm.models_dir().join("c/vectors.gguf")).unwrap().set_len(1).unwrap();
    r.lm.library_ids(&r.lm.found());
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.providers.put_kagent_router(&rows(&[("big", &["chat"]), ("small", &["chat"]), ("vectors", &["chat", "embedding"])])).unwrap();
    assert_eq!(r.lm.router_pick("chat", false).as_deref(), Some("local::small"), "the smallest chat row, never the embedding one");
    assert_eq!(r.lm.router_pick("chat", true).as_deref(), Some("local::big"));
    assert_eq!(r.lm.router_pick("vision", true), None, "no vision row");
    fake.reply(r#"{"event_type": "hack", "direction": "negative"}"#);
    let port = crate::markets::model::RealModel { providers: r.providers.clone(), settings: r.settings.clone(), local: r.lm.clone() };
    let cfg = crate::markets::settings::MarketsSection { local_model: true, ..Default::default() };
    let (text, by) = port.ask("<headline>Exchange hacked</headline>", &cfg).await.unwrap().expect("a local model answered");
    assert_eq!((text.as_str(), by.as_str()), (r#"{"event_type": "hack", "direction": "negative"}"#, "local"));
    let bodies = fake.bodies();
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0]["model"], "small");
    assert_eq!(bodies[0]["response_format"]["json_schema"]["schema"], crate::markets::model::classification_schema());
    assert_eq!(bodies[0]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").count(), 1, "the prompt alone: {}", bodies[0]);
    assert!(bodies[0].get("options").is_none() && bodies[0].get("keep_alive").is_none(), "no Ollama field");
    // Off: no model is asked.
    let off = crate::markets::settings::MarketsSection { local_model: false, cloud_headlines: false, ..Default::default() };
    assert_eq!(port.ask("x", &off).await.unwrap(), None);
    assert_eq!(fake.bodies().len(), 1);
    r.lm.shutdown().await;
}

/// What the training's host (`RealHost`, training.md section 11) does with the router: serve a trained file under its preset id, find the
/// base by the student's id, unserve it. Named here through `LocalModels`: no file outside the training module names it.
#[tokio::test]
async fn a_trained_model_is_served_by_the_router_under_its_preset_and_unserving_unloads_it_and_keeps_the_file() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["other", "rust-coder-v1", "qwen2.5-coder-7b"], Duration::ZERO).await;
    put_model(&r, "x/other.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.lm.ensure_router().await.unwrap();
    let before = super::tests_router::pid_of(&r);
    // The router ran before the training placed its file: serving it restarts the router once, so its provider has the row.
    let gguf = put_model(&r, "trained/rust-coder-v1/rust-coder-v1.gguf");
    assert_eq!(r.lm.router_row_ref("rust-coder-v1"), None);
    let (id, model_ref) = r.lm.router_serve(&gguf).await.unwrap();
    assert_eq!((id.as_str(), model_ref.as_str()), ("rust-coder-v1", "local::rust-coder-v1"));
    assert_ne!(super::tests_router::pid_of(&r), before, "restarted for the new preset");
    assert_eq!(r.lm.router_row_ref("rust-coder-v1").as_deref(), Some("local::rust-coder-v1"), "the offer finds it by its name");
    assert!(r.lm.router_serve(&r.lm.models_dir().join("nowhere.gguf")).await.unwrap_err().ends_with("is not in the library"));
    assert_eq!(r.lm.router_row_ref("qwen2.5-coder-7b"), None, "no base in the library yet");
    put_model(&r, "bases/qwen2.5-coder-7b.gguf");
    r.lm.restart_router().await;
    assert_eq!(r.lm.router_row_ref("qwen2.5-coder-7b").as_deref(), Some("local::qwen2.5-coder-7b"), "the base by the student's id");
    // The evaluation's request goes to the router with the preset id.
    let req = kagent_core::model::ModelRequest { model_ref: model_ref.clone(), system: String::new(), messages: vec![kagent_core::protocol::Message::user("fn add")], tools: Vec::new(), options: Default::default(), layout: Default::default() };
    assert_eq!(super::ask::ask_router(&r.providers, req, &CancellationToken::new()).await.unwrap(), "hello");
    assert_eq!(fake.bodies().last().unwrap()["model"], "rust-coder-v1");
    assert_eq!(fake.status("rust-coder-v1").as_deref(), Some("loaded"));
    r.lm.router_unserve(&gguf).await.unwrap();
    assert_eq!(fake.status("rust-coder-v1").as_deref(), Some("unloaded"));
    assert!(fake.seen().iter().any(|(w, _)| w == "POST /models/unload wait=1"));
    assert!(gguf.is_file(), "the file stays");
    r.lm.router_unserve(&gguf).await.expect("not running is fine");
    r.lm.shutdown().await;
}

#[test]
fn the_schemas_name_the_fields_the_readers_read() {
    assert_eq!(vision::look_schema()["required"], json!(["met"]));
    let c = crate::markets::model::classification_schema();
    for field in ["event_type", "assets", "direction", "scope", "novelty", "confidence"] {
        assert!(c["properties"].get(field).is_some(), "{field}");
    }
}
