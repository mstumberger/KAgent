//! The preview (local-models.md section 13D.2) against the fake store (from documentation, not recorded) and a rig with temporary
//! folders: every ref place is named with `at`, matching is exact, the embedding model and a remote Ollama are kept, the plan id
//! follows the store, and the preview writes nothing.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};

use super::fake_store::{gguf, layer, FakeStore};
use super::store::MODEL;
use super::super::tests::{gpu, rig, Rig};

pub(crate) struct PRig {
    pub r: Rig,
    pub store: FakeStore,
    pub _d: tempfile::TempDir,
}

/// A row of the Ollama provider, with the owner's context window and pinned roles.
pub(crate) fn ollama_row(id: &str, context: Option<u64>) -> kagent_providers::config::ModelEntry {
    kagent_providers::config::ModelEntry {
        id: id.into(),
        name: id.into(),
        enabled: true,
        roles: vec!["chat".into()],
        smart: false,
        config: kagent_providers::config::ModelConfigPatch { context_window: context, ..Default::default() },
        api_type: None,
        details: None,
        capabilities: Default::default(),
        roles_pinned: context.is_some(),
        router_wrote: None, tags: Default::default(),
    }
}

/// A rig with the standard fake store, a loopback Ollama provider with rows for the store's models, and nothing else.
pub(crate) async fn plan_rig() -> PRig {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let d = tempfile::tempdir().unwrap();
    let store = FakeStore::new(d.path());
    store.standard();
    Arc::get_mut(&mut r.lm).unwrap().migrations.cfg.store = Some(vec![store.folder.clone()]);
    r.providers.add_from_template("ollama", None, Some("http://127.0.0.1:11434/v1".into()), None, Default::default(), None).unwrap();
    r.providers
        .update("ollama", |p| {
            p.models = vec![ollama_row("qwen2.5:7b-instruct", Some(16384)), ollama_row("qwen2.5vl:7b", None), ollama_row("qwen4:35b", None), ollama_row("nomic-embed-text:latest", None)];
        })
        .unwrap();
    PRig { r, store, _d: d }
}

pub(crate) fn patch(r: &Rig, v: Value) {
    r.settings.write().unwrap().patch(v).unwrap();
}

fn model<'a>(p: &'a Value, name: &str) -> &'a Value {
    p["models"].as_array().unwrap().iter().find(|m| m["name"] == name).unwrap_or_else(|| panic!("{name} in {p}"))
}

fn reference<'a>(p: &'a Value, at: &str) -> &'a Value {
    p["refs"].as_array().unwrap().iter().find(|m| m["at"] == at).unwrap_or_else(|| panic!("{at} in {}", p["refs"]))
}

async fn preview(r: &Rig) -> Value {
    serde_json::to_value(r.lm.migrate_preview(None).await).unwrap()
}

#[tokio::test]
async fn each_model_gets_its_action_its_target_in_its_own_folder_and_a_predicted_id() {
    let p = plan_rig().await;
    let v = preview(&p.r).await;
    let dir = p.r.lm.models_dir();
    assert_eq!((v["folderFound"].as_bool(), v["ollamaRunning"].as_bool()), (Some(true), Some(true)));
    assert_eq!(v["ollamaFolder"], json!(std::fs::canonicalize(&p.store.folder).unwrap()));
    let q = model(&v, "qwen2.5:7b-instruct");
    assert_eq!((q["kind"].as_str(), q["action"].as_str(), q["presetId"].as_str(), q["chatTemplate"].as_bool(), q["split"].as_u64()), (Some("chat"), Some("link"), Some("qwen2.5-7b-instruct"), Some(true), Some(1)));
    assert_eq!(q["target"], json!(dir.join("kagent/from-ollama/qwen2.5-7b-instruct/qwen2.5-7b-instruct.gguf")));
    let vis = model(&v, "qwen2.5vl:7b");
    assert_eq!((vis["kind"].as_str(), vis["projector"].as_str()), (Some("vision"), Some("separate")));
    let split = model(&v, "qwen4:35b");
    assert_eq!((split["split"].as_u64(), split["presetId"].as_str()), (Some(2), Some("qwen4-35b")));
    assert_eq!(split["target"], json!(dir.join("kagent/from-ollama/qwen4-35b/qwen4-35b-00001-of-00002.gguf")));
    let e = model(&v, "nomic-embed-text:latest");
    assert_eq!((e["kind"].as_str(), e["action"].as_str()), (Some("embedding"), Some("skip")));
    assert!(e["reason"].as_str().unwrap().contains("embeddings stay on Ollama"));
    assert_eq!(v["router"], json!({"installed": false, "providerId": "local"}));
    assert_eq!(v["diskNeededMb"], 0, "a link costs no disk");
    assert!(v["planId"].as_str().unwrap().len() == 64);
}

#[tokio::test]
async fn every_ref_place_is_named_with_at_and_only_exact_refs_count() {
    let p = plan_rig().await;
    let r = &p.r;
    patch(r, json!({
        "chatModel": "ollama::qwen2.5:7b-instruct",
        "fastModel": "ollama::qwen2.5:7b",
        "visionModel": "ollama::qwen2.5vl:7b",
        "imageModel": "ollama::qwen2.5:7b-instruct",
        "memory": {"embeddingModel": "ollama::nomic-embed-text"},
        "routing": {"routes": {"main": {"job": "chat", "entries": [{"model": "gemini::gemini-2.5-flash"}, {"model": "ollama::qwen4:35b"}]}}},
        "someNote": "use ollama::qwen2.5:7b-instruct for this",
    }));
    let agents = r.lm.dirs.config.join("agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(agents.join("x.md"), "---\nname: x\nmodel: ollama::qwen2.5:7b-instruct\n---\nThe model: ollama::qwen2.5:7b-instruct is free text.\n").unwrap();
    let wf = r.lm.dirs.config.join("workflows");
    std::fs::create_dir_all(&wf).unwrap();
    std::fs::write(wf.join("y.yaml"), "members:\n  - name: a\n    model: \"ollama::qwen2.5:7b-instruct\"\n  - model: ollama::qwen2.5:7b-instruct\n").unwrap();
    let flows = r.lm.dirs.config.join("flows");
    std::fs::create_dir_all(&flows).unwrap();
    std::fs::write(flows.join("z.yaml"), "nodes:\n  - id: a\n    model: \"ollama::qwen2.5:7b-instruct\"\n").unwrap();
    let v = preview(r).await;
    let refs = v["refs"].as_array().unwrap();
    let ats: Vec<&str> = refs.iter().map(|x| x["at"].as_str().unwrap()).collect();
    for want in ["chatModel", "fastModel", "visionModel", "imageModel", "memory.embeddingModel", "routing.routes.main.entries[1].model", "agents/x.md:3", "workflows/y.yaml:3", "flows/z.yaml:3"] {
        assert!(ats.contains(&want), "{want} in {ats:?}");
    }
    assert_eq!(refs.len(), 9, "free text and a list item are not refs: {ats:?}");
    assert_eq!(reference(&v, "chatModel")["new"], "local::qwen2.5-7b-instruct");
    assert_eq!(reference(&v, "agents/x.md:3")["new"], "local::qwen2.5-7b-instruct");
    assert_eq!(reference(&v, "workflows/y.yaml:3")["new"], "local::qwen2.5-7b-instruct");
    assert_eq!(reference(&v, "flows/z.yaml:3")["new"], "local::qwen2.5-7b-instruct");
    assert_eq!(reference(&v, "routing.routes.main.entries[1].model")["new"], "local::qwen4-35b");
    assert_eq!(reference(&v, "visionModel")["new"], "local::qwen2.5vl-7b");
    let fast = reference(&v, "fastModel");
    assert!(fast["new"].is_null() && fast["why"].as_str().unwrap().contains("no file of this model"), "qwen2.5:7b is not qwen2.5:7b-instruct: {fast}");
    let emb = reference(&v, "memory.embeddingModel");
    assert!(emb["new"].is_null() && emb["why"].as_str().unwrap().contains("embeddings stay on Ollama"), "matched through :latest, and never moved: {emb}");
    assert!(reference(&v, "imageModel")["new"].is_null());
    // The provider stays on: the embedding model, the kept refs and the list item name it.
    let prov = &v["providers"][0];
    assert_eq!((prov["id"].as_str(), prov["local"].as_bool(), prov["disableAfter"].as_bool()), (Some("ollama"), Some(true), Some(false)));
    let kept = prov["keptBy"].to_string();
    assert!(kept.contains("memory.embeddingModel") && kept.contains("fastModel") && kept.contains("y.yaml:4 names ollama") && kept.contains("x.md:5 names ollama"), "{kept}");
}

#[tokio::test]
async fn a_tag_matches_through_latest_and_a_vision_place_needs_a_separate_projector() {
    let p = plan_rig().await;
    let w = gguf("gemma3", "gemma", true, None);
    let h = p.store.blob(&w);
    p.store.manifest("manifests", ["registry.ollama.ai", "library", "gemma3", "latest"], vec![layer(MODEL, &h, w.len())], json!({}));
    patch(&p.r, json!({"chatModel": "ollama::kagent/mine", "visionModel": "ollama::gemma3", "fallbackModel": "ollama::gemma3:latest"}));
    let v = preview(&p.r).await;
    assert_eq!(reference(&v, "chatModel")["new"], "local::mine-latest", "kagent/mine is kagent/mine:latest");
    let g = model(&v, "gemma3:latest");
    assert_eq!((g["projector"].as_str(), g["kind"].as_str()), (Some("maybeMerged"), Some("chat")));
    assert!(g["reason"].as_str().unwrap().contains("may be merged"));
    let vis = reference(&v, "visionModel");
    assert!(vis["new"].is_null() && vis["why"].as_str().unwrap().contains("merged projector reads no images"), "{vis}");
    assert_eq!(reference(&v, "fallbackModel")["new"], "local::gemma3-latest", "as a chat model it can move, after the load test");
}

#[tokio::test]
async fn an_ollama_that_is_not_on_this_machine_is_not_migrated() {
    let p = plan_rig().await;
    let far = p.r.providers.add_from_template("ollama", None, Some("http://10.0.0.5:11434/v1".into()), None, Default::default(), None).unwrap();
    patch(&p.r, json!({"chatModel": format!("{}::qwen2.5:7b-instruct", far.id)}));
    let v = preview(&p.r).await;
    assert!(v["refs"].as_array().unwrap().is_empty(), "{}", v["refs"]);
    let row = v["providers"].as_array().unwrap().iter().find(|x| x["id"] == far.id.as_str()).unwrap();
    assert_eq!((row["local"].as_bool(), row["disableAfter"].as_bool()), (Some(false), Some(false)));
    assert!(row["keptBy"].to_string().contains("not on this machine"));
    let ours = v["providers"].as_array().unwrap().iter().find(|x| x["id"] == "ollama").unwrap();
    // Nothing names the local one, but the embedding model of its rows stays on Ollama: it stays on, and the preview says which.
    assert_eq!(ours["disableAfter"], false, "{ours}");
    assert!(ours["keptBy"].to_string().contains("model nomic-embed-text:latest stays on Ollama"), "{ours}");
}

#[tokio::test]
async fn the_plan_id_is_stable_and_changes_when_a_blob_goes() {
    let p = plan_rig().await;
    let a = preview(&p.r).await;
    let b = preview(&p.r).await;
    assert_eq!(a["planId"], b["planId"]);
    let hex = a["models"].as_array().unwrap().iter().find(|m| m["name"] == "qwen2.5:7b-instruct").unwrap()["digest"].as_str().unwrap().to_string();
    std::fs::remove_file(p.store.blobs().join(format!("sha256-{hex}"))).unwrap();
    let c = preview(&p.r).await;
    assert_ne!(a["planId"], c["planId"]);
    let q = model(&c, "qwen2.5:7b-instruct");
    assert_eq!(q["action"], "skip");
    assert!(q["reason"].as_str().unwrap().contains("is missing"));
}

#[tokio::test]
async fn no_folder_says_where_it_looked_and_a_typed_folder_wins() {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let d = tempfile::tempdir().unwrap();
    let nowhere = d.path().join("nowhere");
    Arc::get_mut(&mut r.lm).unwrap().migrations.cfg.store = Some(vec![nowhere.clone()]);
    let v = serde_json::to_value(r.lm.migrate_preview(None).await).unwrap();
    assert_eq!((v["folderFound"].as_bool(), v["models"].as_array().unwrap().len()), (Some(false), 0));
    assert!(v["notes"][0].as_str().unwrap().contains(&format!("no Ollama models folder at {}", nowhere.display())), "{}", v["notes"]);
    let store = FakeStore::new(d.path());
    store.simple("typed", "1b", "llama", true);
    let v = serde_json::to_value(r.lm.migrate_preview(Some(store.folder.to_str().unwrap())).await).unwrap();
    assert_eq!((v["folderFound"].as_bool(), v["models"][0]["name"].as_str()), (Some(true), Some("typed:1b")));
    let v = serde_json::to_value(r.lm.migrate_preview(Some("relative/folder")).await).unwrap();
    assert!(v["notes"][0].as_str().unwrap().contains("not an absolute path"));
}

#[tokio::test]
async fn a_slug_clash_gets_the_digest_and_two_tags_of_one_model_share_a_folder() {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let d = tempfile::tempdir().unwrap();
    let f = FakeStore::new(d.path());
    Arc::get_mut(&mut r.lm).unwrap().migrations.cfg.store = Some(vec![f.folder.clone()]);
    let ha = f.simple("a", "b-c", "llama", true);
    let hb = f.simple("a-b", "c", "llama", true);
    // The same weights under two tags.
    let w = gguf("llama", "shared", true, None);
    let hs = f.blob(&w);
    for tag in ["1b", "latest"] {
        f.manifest("manifests", ["registry.ollama.ai", "library", "same", tag], vec![layer(MODEL, &hs, w.len())], json!({}));
    }
    // A folder of the library that already holds another file.
    let taken = r.lm.models_dir().join("kagent/from-ollama/odd-1b");
    std::fs::create_dir_all(&taken).unwrap();
    std::fs::write(taken.join("mine.txt"), b"the owner's").unwrap();
    let ho = f.simple("odd", "1b", "llama", true);
    let v = serde_json::to_value(r.lm.migrate_preview(None).await).unwrap();
    let dir = r.lm.models_dir().join("kagent/from-ollama");
    assert_eq!(model(&v, "a:b-c")["target"], json!(dir.join("a-b-c/a-b-c.gguf")));
    assert_eq!(model(&v, "a-b:c")["target"], json!(dir.join(format!("a-b-c-{}/a-b-c-{}.gguf", &hb[..6], &hb[..6]))));
    assert_eq!(model(&v, "same:1b")["target"], model(&v, "same:latest")["target"], "one folder for one digest");
    assert_eq!(model(&v, "same:1b")["target"], json!(dir.join("same-1b/same-1b.gguf")));
    assert_eq!(model(&v, "odd:1b")["target"], json!(dir.join(format!("odd-1b-{}/odd-1b-{}.gguf", &ho[..6], &ho[..6]))));
    let _ = ha;
}

#[tokio::test]
async fn a_model_already_linked_or_in_the_library_is_not_linked_again() {
    let p = plan_rig().await;
    let dir = p.r.lm.models_dir();
    let v = preview(&p.r).await;
    let q = model(&v, "qwen2.5:7b-instruct");
    let target = PathBuf::from(q["target"].as_str().unwrap());
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::hard_link(p.store.blobs().join(format!("sha256-{}", q["digest"].as_str().unwrap())), &target).unwrap();
    // A model KAgent registered from a library file is that file.
    let lib = dir.join("x/mine.gguf");
    std::fs::create_dir_all(lib.parent().unwrap()).unwrap();
    std::fs::write(&lib, gguf("llama", "mine", true, None)).unwrap();
    let reg = p.r.lm.dirs.data.join("models/registered.json");
    std::fs::create_dir_all(reg.parent().unwrap()).unwrap();
    std::fs::write(&reg, serde_json::to_vec(&json!({"schemaVersion": 1, "ollama": {lib.to_string_lossy(): "kagent/mine"}})).unwrap()).unwrap();
    let v = preview(&p.r).await;
    let q = model(&v, "qwen2.5:7b-instruct");
    assert_eq!((q["action"].as_str(), q["target"].as_str()), (Some("alreadyMigrated"), target.to_str()));
    let m = model(&v, "kagent/mine:latest");
    assert_eq!((m["action"].as_str(), m["target"].as_str(), m["presetId"].as_str()), (Some("alreadyInLibrary"), lib.to_str(), Some("mine")));
}

#[tokio::test]
async fn project_rules_that_name_ollama_get_the_router_and_the_owner_values_are_listed() {
    let p = plan_rig().await;
    let project = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(project.path()).unwrap().to_string_lossy().into_owned();
    patch(&p.r, json!({"projectRules": {"rules": {folder.clone(): {"mode": "allow", "providers": ["ollama", "anthropic"]}}}}));
    let v = preview(&p.r).await;
    assert_eq!(v["projectRules"], json!([{"folder": folder, "providers": ["ollama", "anthropic"], "add": "local"}]));
    let ov = &v["ownerValues"];
    assert_eq!(ov.as_array().unwrap().len(), 1, "{ov}");
    assert_eq!((ov[0]["ref"].as_str(), ov[0]["values"]["contextWindow"].as_u64()), (Some("ollama::qwen2.5:7b-instruct"), Some(16384)));
    assert_eq!(ov[0]["values"]["roles"], json!(["chat"]));
}

#[tokio::test]
async fn the_preview_writes_nothing_in_the_store_or_in_kagents_folders() {
    let p = plan_rig().await;
    patch(&p.r, json!({"chatModel": "ollama::qwen2.5:7b-instruct"}));
    let before = p.store.snapshot();
    let v = preview(&p.r).await;
    assert_eq!(model(&v, "qwen2.5:7b-instruct")["action"], "link");
    assert_eq!(p.store.snapshot(), before, "Ollama's folder is the same");
    assert!(!p.r.lm.models_dir().join("kagent/from-ollama").exists(), "no target folder is made");
    assert!(!p.r.lm.dirs.data.join("models/preset-ids.json").exists(), "no id is given");
    assert!(!p.r.lm.dirs.data.join("migrations").exists());
    assert_eq!(p.r.settings.read().unwrap().chat_model, "ollama::qwen2.5:7b-instruct");
}
