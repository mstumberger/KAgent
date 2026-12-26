//! The runtimes against a fake Ollama: registering a file and the measured speed (local-models.md sections 12 and 14); the router
//! of section 13 is `tests_router.rs`. Nothing here reaches a real Ollama or starts a real model server.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::pull::Refusal;
use super::tests::{gpu, rig, Rig};
use super::LocalModels;

const TINY: &[u8] = include_bytes!("fixtures/tiny.gguf");

fn put_model(r: &Rig, rel: &str) -> PathBuf {
    let p = r.lm.models_dir().join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, TINY).unwrap();
    p
}

async fn wait_for(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..500 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timeout: {what}");
}

// ---- Ollama ----

/// Register's code is the two-way door of models-folder.md section 12: these tests open it (the daemon keeps it shut, `tests_pull.rs`).
async fn door_open() -> Rig {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    Arc::get_mut(&mut r.lm).unwrap().new_into_ollama = true;
    r
}

#[tokio::test]
async fn a_file_is_registered_through_a_modelfile_and_appears_as_a_model_of_the_provider() {
    let r = door_open().await;
    let path = put_model(&r, "kagent/hf/acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    let name = r.lm.register_ollama(path.to_str().unwrap(), None).await.unwrap();
    assert_eq!(name, "kagent/tiny-q4_k_m");
    let create = r.ollama.seen_at("/api/create");
    assert_eq!(create.len(), 1);
    let body: Value = serde_json::from_str(&create[0].2).unwrap();
    assert_eq!(body["model"], "kagent/tiny-q4_k_m");
    assert_eq!(body["modelfile"], format!("FROM {}\nPARAMETER num_ctx 32768\n", path.display()), "the Modelfile points at the file");
    let on_disk = std::fs::read_to_string(r.lm.dirs.data.join("models/modelfiles/kagent__tiny-q4_k_m.Modelfile")).unwrap();
    assert_eq!(on_disk, body["modelfile"], "the same text is kept where the owner can read it");
    // The row of the provider: on, a chat role from the header, its context length.
    let p = r.lm.ollama_provider().unwrap();
    let row = p.models.iter().find(|m| m.id.starts_with("kagent/tiny-q4_k_m")).expect("a row");
    assert!(row.enabled && row.roles == vec!["chat".to_string()] && row.config.context_window == Some(32768), "{row:?}");
    assert_eq!(row.config.supports_image, Some(false));
    // The library says so, and registering twice is refused.
    let lib = r.lm.library_view(false).await;
    assert_eq!(lib["files"][0]["ollama"], json!({"registered": true, "name": "kagent/tiny-q4_k_m"}));
    assert!(matches!(r.lm.register_ollama(path.to_str().unwrap(), None).await, Err(Refusal::Conflict(m)) if m.contains("already registered")));
    assert!(path.exists());
}

#[tokio::test]
async fn unregistering_removes_the_model_from_ollama_and_keeps_the_file_and_is_refused_while_a_setting_names_it() {
    let r = door_open().await;
    let path = put_model(&r, "kagent/hf/acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    let name = r.lm.register_ollama(path.to_str().unwrap(), Some("kagent/mine")).await.unwrap();
    assert_eq!(name, "kagent/mine");
    let p = r.lm.ollama_provider().unwrap();
    let id = p.models.iter().find(|m| m.id.starts_with("kagent/mine")).unwrap().id.clone();
    r.settings.write().unwrap().chat_model = format!("{}::{id}", p.id);
    let err = r.lm.unregister_ollama(path.to_str().unwrap()).await.unwrap_err();
    assert!(matches!(&err, Refusal::Conflict(m) if m.contains("still set as chatModel")), "{err:?}");
    assert!(r.ollama.has(&id));
    r.settings.write().unwrap().chat_model = String::new();
    r.lm.unregister_ollama(path.to_str().unwrap()).await.unwrap();
    assert!(!r.ollama.has(&id), "gone from Ollama");
    assert!(r.lm.ollama_provider().unwrap().models.iter().all(|m| !m.id.starts_with("kagent/mine")), "gone from the provider");
    assert!(path.exists(), "the file is never deleted by this");
    assert!(matches!(r.lm.unregister_ollama(path.to_str().unwrap()).await, Err(Refusal::Missing(_))));
}

#[tokio::test]
async fn deleting_a_registered_file_unregisters_it_first() {
    let r = door_open().await;
    let path = put_model(&r, "kagent/hf/acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    r.lm.register_ollama(path.to_str().unwrap(), None).await.unwrap();
    r.lm.delete_file(path.to_str().unwrap(), 0).await.unwrap();
    assert!(!path.exists());
    assert!(r.ollama.state.lock().unwrap().models.is_empty(), "the model is gone from Ollama too");
    assert!(r.lm.ollama_name_of(path.to_str().unwrap()).is_none());
}

#[tokio::test]
async fn an_ollama_that_refuses_gives_its_words_and_the_command_to_run_by_hand() {
    let r = door_open().await;
    let path = put_model(&r, "kagent/hf/acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    r.ollama.reject_create("unknown parameter 'modelfile'");
    let err = r.lm.register_ollama(path.to_str().unwrap(), None).await.unwrap_err();
    let Refusal::Upstream(why) = err else { panic!("{err:?}") };
    assert!(why.contains("unknown parameter 'modelfile'") && why.contains("ollama create kagent/tiny-q4_k_m -f ") && why.contains(".Modelfile"), "{why}");
    assert!(r.lm.ollama_name_of(path.to_str().unwrap()).is_none(), "nothing is recorded");
    assert!(matches!(r.lm.register_ollama("/not/in/the/library.gguf", None).await, Err(Refusal::Missing(_))));
    assert!(matches!(r.lm.register_ollama(path.to_str().unwrap(), Some("bad name!")).await, Err(Refusal::Invalid(_))));
}

#[tokio::test]
async fn no_ollama_is_a_sentence_and_nothing_else_happens() {
    let mut r = door_open().await;
    let path = put_model(&r, "kagent/hf/acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    Arc::get_mut(&mut r.lm).unwrap().base_override = Some(closed);
    let err = r.lm.register_ollama(path.to_str().unwrap(), None).await.unwrap_err();
    assert!(matches!(&err, Refusal::Conflict(m) if m.contains("Ollama is not reachable") && m.contains("does not install Ollama")), "{err:?}");
    assert!(r.lm.ollama_provider().is_none(), "not even a provider was added");
}

// ---- measured speed ----

#[tokio::test]
async fn the_first_answer_of_a_registered_model_is_followed_by_one_measurement() {
    let r = door_open().await;
    let path = put_model(&r, "kagent/hf/acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    let name = r.lm.register_ollama(path.to_str().unwrap(), None).await.unwrap();
    r.ollama.load(&format!("{name}:latest"), 4096 * 1024 * 1024);
    let p = r.lm.ollama_provider().unwrap();
    let lib = r.lm.library_view(false).await;
    assert!(lib["files"][0]["measured"].is_null(), "not measured yet");

    // A model that is not from the library is never measured.
    r.lm.note_answer(&p.id, "qwen2.5:7b-instruct");
    r.lm.note_answer("some-cloud", "gpt");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(r.ollama.seen_at("/api/generate").is_empty());

    r.lm.note_answer(&p.id, &format!("{name}:latest"));
    let key = path.to_string_lossy().into_owned();
    wait_for("the measurement", || r.lm.measured_of(&key).is_some()).await;
    let m = r.lm.measured_of(&key).unwrap();
    assert_eq!((m.tokens_per_second, m.memory_mb), (16.0, Some(4096)), "64 tokens in 4 s, and what Ollama says is loaded");
    let lib = r.lm.library_view(false).await;
    assert_eq!(lib["files"][0]["measured"]["tokensPerSecond"], 16.0);
    // The second answer does not measure again.
    r.lm.note_answer(&p.id, &format!("{name}:latest"));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(r.ollama.seen_at("/api/generate").len(), 1);
    // The owner's list says it too, for the same repository and file.
    assert!(r.lm.measured_for("acme/Tiny-GGUF", "Tiny-Q4_K_M.gguf")["tokensPerSecond"] == 16.0);
    // And a new measurement replaces it.
    r.ollama.generates(100, 4_000_000_000);
    r.lm.measure_now(&key).await.unwrap();
    assert_eq!(r.lm.measured_of(&key).unwrap().tokens_per_second, 25.0);
}

#[tokio::test]
async fn measuring_needs_a_runtime_that_has_the_model() {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    Arc::get_mut(&mut r.lm).unwrap().router_cfg.search_path = false;
    let path = put_model(&r, "kagent/hf/acme/Tiny-GGUF/Tiny-Q4_K_M.gguf");
    assert!(matches!(r.lm.measure_now(path.to_str().unwrap()).await, Err(Refusal::Conflict(m)) if m.contains("register the file")));
    let _: Option<&LocalModels> = None;
}
