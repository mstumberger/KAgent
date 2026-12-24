//! KAgent's router finds nothing but the presets (models-folder.md section 3, M1 of the security review): its environment points every
//! cache variable at an empty folder of KAgent's, `--offline` is passed when the build has it, and an id that is not a preset is refused
//! by the daemon before a request with it leaves. Against the fake `llama-server` and the fake router HTTP; nothing real runs.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::pull::Refusal;
use super::router::Hook;
use super::tests_router::{put_model, router_rig, wait_for, wait_logged, STAYS};

/// The fake writes its environment next to itself, then stays up.
fn says_env() -> String {
    format!("env > \"$(dirname \"$0\")/env.txt\"\n{STAYS}")
}

fn env_of(bins: &Path) -> Vec<(String, String)> {
    std::fs::read_to_string(bins.join("env.txt")).unwrap_or_default().lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[tokio::test]
async fn the_router_child_has_an_empty_private_cache_and_runs_offline() {
    let (r, _fake, log, bins) = router_rig(&says_env(), &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    r.lm.ensure_router().await.unwrap();
    let args = wait_logged(&log, 1).await;
    assert!(args.split(' ').any(|a| a == "--offline"), "the help of b13435 shows --offline: {args}");
    wait_for("the fake to write its environment", || env_of(bins.path()).iter().any(|(k, _)| k == "LLAMA_CACHE")).await;
    let env = env_of(bins.path());
    let empty = r.lm.dirs.data.join("models/router-no-cache");
    for k in ["LLAMA_CACHE", "HF_HUB_CACHE", "HF_HOME"] {
        assert_eq!(env.iter().find(|(n, _)| n == k).map(|(_, v)| PathBuf::from(v)), Some(empty.clone()), "{k}: {env:?}");
    }
    let xdg = r.lm.dirs.data.join("models/router-xdg");
    assert_eq!(env.iter().find(|(n, _)| n == "XDG_CACHE_HOME").map(|(_, v)| PathBuf::from(v)), Some(xdg.clone()), "inside the data folder: {env:?}");
    assert!(xdg.starts_with(&r.lm.dirs.data));
    assert_eq!(std::fs::symlink_metadata(&xdg).unwrap().permissions().mode() & 0o777, 0o700);
    for k in ["HF_TOKEN", "LLAMA_ARG_MODELS_DIR", "LLAMA_ARG_MODEL_URL", "LLAMA_ARG_HF_REPO", "KAGENT_TOKEN"] {
        assert!(!env.iter().any(|(n, _)| n == k), "{k} is never passed: {env:?}");
    }
    let m = std::fs::symlink_metadata(&empty).unwrap();
    assert!(m.is_dir() && m.permissions().mode() & 0o777 == 0o700);
    assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0, "kept empty");
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_file_in_the_empty_cache_folder_stops_the_start() {
    let (r, _fake, log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    let empty = r.lm.dirs.data.join("models/router-no-cache");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::write(empty.join("stray.gguf"), b"GGUF").unwrap();
    let e = r.lm.ensure_router().await.unwrap_err();
    assert!(e.contains("holds files"), "{e}");
    assert!(super::tests_router::logged(&log).is_empty(), "never started");
}

#[tokio::test]
async fn a_model_file_in_the_second_cache_folder_stops_the_start_but_a_small_file_does_not() {
    let (r, _fake, log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    let xdg = r.lm.dirs.data.join("models/router-xdg");
    std::fs::create_dir_all(xdg.join("llama.cpp")).unwrap();
    std::fs::write(xdg.join("llama.cpp/by-itself.json"), b"{}").unwrap();
    std::fs::write(xdg.join("llama.cpp/a_b_m.gguf"), b"GGUF").unwrap();
    let e = r.lm.ensure_router().await.unwrap_err();
    assert!(e.contains("holds a model file"), "{e}");
    assert!(super::tests_router::logged(&log).is_empty(), "never started");
    std::fs::remove_file(xdg.join("llama.cpp/a_b_m.gguf")).unwrap();
    r.lm.ensure_router().await.expect("a small file that is no model does not stop the start");
    r.lm.shutdown().await;
}

#[tokio::test]
async fn an_id_that_is_not_a_preset_is_refused_before_any_request_leaves() {
    // The fake router also lists a model it "found in its cache".
    let (r, fake, _log, _bins) = router_rig(STAYS, &["tiny", "from-the-cache"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.lm.ensure_router().await.unwrap();
    // Fetch models of the router's provider keeps the presets only.
    let p = crate::api::providers::refresh_models(&r.providers, "local").await.map_err(|e| e.2).unwrap();
    let ids: Vec<&str> = p.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["tiny"], "an id the router found elsewhere never becomes a row");
    // A row of that id typed by hand: a chat is refused before it is sent.
    r.providers.update("local", |p| {
        let mut row = p.models[0].clone();
        row.id = "from-the-cache".into();
        p.models.push(row);
    }).unwrap();
    let client = kagent_providers::ProvidersClient::new(r.providers.clone());
    let req = kagent_core::model::ModelRequest { model_ref: "local::from-the-cache".into(), system: String::new(), messages: vec![kagent_core::protocol::Message::user("hi")], tools: vec![], options: Default::default(), layout: Default::default() };
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let e = format!("{:#}", kagent_core::model::ModelClient::complete(&client, req, tx, tokio_util::sync::CancellationToken::new()).await.unwrap_err());
    assert!(e.contains("from-the-cache is not a model of KAgent's router"), "{e}");
    let mut resolved = r.providers.resolve("local::from-the-cache").unwrap();
    assert!(r.providers.reach(&mut resolved).await.is_err());
    // The owner's Load and Unload take presets only.
    assert!(matches!(r.lm.router_load("from-the-cache").await, Err(Refusal::Missing(_))));
    assert!(matches!(r.lm.router_unload("from-the-cache").await, Err(Refusal::Missing(_))));
    let seen = fake.seen();
    assert!(!seen.iter().any(|(w, _)| w.starts_with("POST")), "no request with the id left: {seen:?}");
    assert!(fake.bodies().is_empty());
    assert_eq!(r.lm.router.st.lock().unwrap().in_flight, 0);
    // The preset itself works.
    r.lm.router_load("tiny").await.unwrap();
    r.lm.shutdown().await;
}

/// The router endpoints the daemon and the provider layer POST or DELETE to: only load and unload, never `POST /models` (a download
/// into the router's cache) or `DELETE /models`.
#[test]
fn kagent_never_asks_a_router_to_download_or_delete_a_model() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found = Vec::new();
    for dir in [crates.join("kagentd/src"), crates.join("kagent-providers/src")] {
        let mut todo = vec![dir];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                if p.is_dir() {
                    todo.push(p);
                    continue;
                }
                if !name.ends_with(".rs") || name.starts_with("tests") || name.starts_with("fake") {
                    continue;
                }
                let text = std::fs::read_to_string(&p).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap_or("");
                for verb in [".post(format!(\"", ".delete(format!(\""] {
                    for (i, _) in code.match_indices(verb) {
                        let rest = &code[i + verb.len()..];
                        let url = &rest[..rest.find('"').unwrap_or(0)];
                        if url.contains("/models") && !url.contains("/v1/") && !url.contains(":generateContent") {
                            found.push(format!("{} {url}", &verb[1..verb.find('(').unwrap()]));
                        }
                    }
                }
            }
        }
    }
    found.sort();
    assert_eq!(found, ["post {root}/models/load", "post {root}/models/unload?wait=1"]);
}
