//! A project's rule over its memories (memory.md section 12): a memory keeps the project of the turn that wrote it, and its vector is
//! made only by an embedding model the rule allows. Fake providers on loopback record every request: the refused one records nothing.

use std::sync::{Arc, OnceLock, RwLock};

use kagent_core::model::CALL_PROJECT;
use kagent_providers::ProviderStore;
use serde_json::json;

use super::testing::{call, hub_with, new};
use super::*;
use crate::project_rules::fake::{http_for, Fake};
use crate::settings::Settings;

/// The local provider is `custom` (loopback), the remote one `custom-2` (`remote.test`, not local); each has the model `m`.
pub(super) const LOCAL: &str = "custom::m";
pub(super) const REMOTE: &str = "custom-2::m";

pub(super) struct Rig {
    pub _dir: tempfile::TempDir,
    pub _hub_dir: tempfile::TempDir,
    /// The project folder, canonical.
    pub acme: String,
    pub hub: Arc<MemoryHub>,
    pub settings: Arc<RwLock<Settings>>,
    pub providers: Arc<ProviderStore>,
    pub local: Fake,
    pub remote: Fake,
}

/// An embeddings server that answers one vector per request (the tests send one memory per request).
async fn embeddings() -> Fake {
    let body = r#"{"data":[{"index":0,"embedding":[1.0,0.0]}]}"#;
    Fake::with_response(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await
}

/// A hub whose embedding model is `model`, with the project `acme` under `rule` (null: no rule), the rules installed into the providers.
pub(super) async fn rig(model: &str, rule: serde_json::Value) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("acme")).unwrap();
    let acme = std::fs::canonicalize(dir.path().join("acme")).unwrap().display().to_string();
    let (local, remote) = (embeddings().await, embeddings().await);
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    for (name, base) in [("L", local.local()), ("R", remote.remote())] {
        let p = providers.add_from_template("custom", Some(name.into()), Some(base), Some("k-0001-secret".into()), Default::default(), None).unwrap();
        providers.update(&p.id, |p| p.models = vec![crate::project_rules::tests::row("m")]).unwrap();
    }
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    settings.write().unwrap().patch(json!({"memory": {"embeddingModel": model}})).unwrap();
    if !rule.is_null() {
        settings.write().unwrap().patch(json!({"projectRules": {"rules": {&acme: rule}}})).unwrap();
    }
    crate::project_rules::install(&providers, settings.clone());
    let (hub, hub_dir, _) = hub_with(Arc::new(OnceLock::from(settings.clone())));
    hub.set_embedder(Arc::new(ProviderEmbedder::with_http(providers.clone(), http_for(remote.port))));
    Rig { _dir: dir, _hub_dir: hub_dir, acme, hub, settings, providers, local, remote }
}

impl Rig {
    /// A memory of `project` written straight into the store (no background sync: the test syncs).
    pub fn put(&self, name: &str, body: &str, project: Option<&str>) {
        let m = NewMemory { project: project.map(String::from), ..new(name, MemoryType::Project, body) };
        self.hub.store().save(&m, None, SaveMode::Overwrite).unwrap();
    }

    pub fn memory(&self, name: &str) -> Memory {
        self.hub.get(name).unwrap()
    }

    /// Every body the fake received, as one text.
    pub fn sent(fake: &Fake) -> String {
        fake.bodies().join("\n")
    }
}

#[tokio::test]
async fn a_memory_saved_in_a_projects_turn_keeps_its_canonical_folder_and_the_owners_has_none() {
    let r = rig("", serde_json::Value::Null).await;
    let link = r._dir.path().join("link");
    std::os::unix::fs::symlink(&r.acme, &link).unwrap();
    let save = MemorySaveFor::tool(&r.hub);
    let input = json!({"name": "acme-build", "type": "project", "content": "acme builds with make release"});
    let (error, said) = CALL_PROJECT.scope(Some(format!("{}/./", link.display())), call(save.as_ref(), input)).await;
    assert!(!error, "{said}");
    assert_eq!(r.memory("acme-build").project.as_deref(), Some(r.acme.as_str()), "the folder as the rules key it: canonical");
    let file = std::fs::read_to_string(r.hub.store().path("acme-build")).unwrap();
    assert!(file.contains(&format!("\nproject: {}\n", r.acme)), "{file}");

    // The owner's own memory (the API) carries none; an older file without the key loads as none.
    let owner = crate::memory::http::insert(&r.hub, &json!({"name": "mine", "type": "user", "content": "I like tea"})).unwrap();
    assert_eq!(owner.project, None);
    std::fs::write(r.hub.store().path("old"), "---\nname: old\ntype: project\nsource: agent\nreviewed: false\n---\nold text\n").unwrap();
    assert_eq!(r.memory("old").project, None, "no guess, no backfill");

    // A turn of no project cannot overwrite the project's memory, a turn of the project can; an edit by the owner keeps it.
    let (error, said) = call(save.as_ref(), json!({"name": "acme-build", "type": "project", "content": "overwritten"})).await;
    assert!(error && said.contains("belongs to another project"), "{said}");
    let (error, said) = CALL_PROJECT.scope(Some(r.acme.clone()), call(save.as_ref(), json!({"name": "acme-build", "type": "project", "content": "acme builds with make dist"}))).await;
    assert!(!error, "{said}");
    let edited = crate::memory::http::edit(&r.hub, "acme-build", &json!({"content": "acme builds with make all"})).unwrap();
    assert_eq!(edited.project.as_deref(), Some(r.acme.as_str()), "the owner's edit keeps the project");
    // A turn of a project may take over a memory of none (it gains the project).
    let (error, _) = CALL_PROJECT.scope(Some(r.acme.clone()), call(save.as_ref(), json!({"name": "old", "type": "project", "content": "new text"}))).await;
    assert!(!error);
    assert_eq!(r.memory("old").project.as_deref(), Some(r.acme.as_str()));
}

#[tokio::test]
async fn a_ruled_memory_is_not_sent_to_a_refused_embedding_model_it_is_kept_marked_and_found_by_words() {
    let r = rig(REMOTE, json!({"mode": "localOnly"})).await;
    r.put("acme-secret", "kryptonite pipeline lives in acme/build.rs", Some(&r.acme));
    r.put("tea", "the owner drinks green tea", None);
    assert_eq!(r.hub.sync_vectors().await.unwrap(), 1, "the memory with no project is embedded as before");
    assert_eq!(r.remote.count(), 1, "one request: the memory with no project");
    let sent = Rig::sent(&r.remote);
    assert!(sent.contains("green tea") && !sent.contains("kryptonite"), "{sent}");
    assert_eq!(r.local.count(), 0);

    let mark = r.hub.not_embedded(&r.memory("acme-secret")).expect("marked");
    assert!(mark.starts_with("not embedded: project acme allows only local providers; the embedding model m is at R (http://remote.test:"), "{mark}");
    assert!(mark.ends_with("It is found by words only until an embedding model the rule allows is set."), "{mark}");
    assert!(!mark.contains("k-0001-secret"), "no key in a mark");
    let status = r.hub.index_status();
    assert_eq!((status.total, status.indexed, status.stale, status.refused), (2, 1, 0, 1), "a refused memory is not waiting: the page stops polling");
    let view = crate::memory::http::overview(&r.hub);
    let row = view.memories.iter().find(|m| m.name == "acme-secret").unwrap();
    assert_eq!((row.project.as_deref(), row.not_embedded.as_deref()), (Some(r.acme.as_str()), Some(mark.as_str())));
    assert_eq!(r.hub.search("kryptonite pipeline", 5).first().map(|m| m.name.as_str()), Some("acme-secret"), "found by words");

    // Every later sync asks again and sends nothing while the rule refuses (a rebuild, the next start).
    r.hub.sync_vectors().await.unwrap();
    r.hub.sync_vectors().await.unwrap();
    assert!(!Rig::sent(&r.remote).contains("kryptonite"));
}

#[tokio::test]
async fn a_change_of_the_rule_or_of_the_model_makes_the_vector_and_drops_the_mark() {
    let r = rig(REMOTE, json!({"mode": "localOnly"})).await;
    r.put("acme-secret", "kryptonite pipeline", Some(&r.acme));
    r.hub.sync_vectors().await.unwrap();
    assert_eq!((r.remote.count(), r.local.count()), (0, 0));
    assert!(r.hub.not_embedded(&r.memory("acme-secret")).is_some());

    // The model changes to the local one: the rule allows it, the vector is made there.
    r.settings.write().unwrap().patch(json!({"memory": {"embeddingModel": LOCAL}})).unwrap();
    assert_eq!(r.hub.sync_vectors().await.unwrap(), 1);
    assert!(Rig::sent(&r.local).contains("kryptonite") && r.remote.count() == 0);
    assert_eq!(r.hub.not_embedded(&r.memory("acme-secret")), None);

    // Back to the remote model: refused again (its vector of the local model is stale for it, and is not sent).
    r.settings.write().unwrap().patch(json!({"memory": {"embeddingModel": REMOTE}})).unwrap();
    r.hub.sync_vectors().await.unwrap();
    assert_eq!(r.remote.count(), 0);
    assert!(r.hub.not_embedded(&r.memory("acme-secret")).is_some());

    // The rule allows the remote provider: the next sync sends it.
    r.settings.write().unwrap().patch(json!({"projectRules": {"rules": {&r.acme: {"mode": "allow", "providers": ["custom-2"]}}}})).unwrap();
    assert_eq!(r.hub.sync_vectors().await.unwrap(), 1);
    assert!(Rig::sent(&r.remote).contains("kryptonite"));
    assert_eq!(r.hub.not_embedded(&r.memory("acme-secret")), None);
    assert_eq!(r.hub.index_status().refused, 0);
}

#[tokio::test]
async fn rules_that_cannot_be_read_send_no_memory_of_a_project() {
    let r = rig(REMOTE, serde_json::Value::Null).await;
    r.providers.set_rule_source(Arc::new(|_| Err("the settings file is broken".into())));
    r.put("acme-secret", "kryptonite pipeline", Some(&r.acme));
    r.put("tea", "the owner drinks green tea", None);
    r.hub.sync_vectors().await.unwrap();
    assert!(!Rig::sent(&r.remote).contains("kryptonite"), "fail closed");
    assert!(Rig::sent(&r.remote).contains("green tea"), "a memory with no project is not affected");
    let mark = r.hub.not_embedded(&r.memory("acme-secret")).unwrap();
    assert!(mark.starts_with("not embedded: the project rules cannot be read"), "{mark}");
}

#[tokio::test]
async fn a_save_in_a_ruled_turn_is_embedded_in_the_background_without_reaching_the_refused_model() {
    let r = rig(REMOTE, json!({"mode": "localOnly"})).await;
    let save = MemorySaveFor::tool(&r.hub);
    let input = json!({"name": "acme-secret", "type": "project", "content": "kryptonite pipeline"});
    let (error, said) = CALL_PROJECT.scope(Some(r.acme.clone()), call(save.as_ref(), input)).await;
    assert!(!error, "{said}");
    // The save started the background sync (a task of its own, without the turn's scope): it marks the memory.
    for _ in 0..100 {
        if r.hub.not_embedded(&r.memory("acme-secret")).is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(r.hub.not_embedded(&r.memory("acme-secret")).is_some(), "marked by the background sync");
    assert_eq!(r.remote.count(), 0, "the refused fake was never connected to");
}

#[tokio::test]
async fn the_query_of_a_search_in_a_ruled_turn_never_reaches_a_refused_model_and_the_words_still_find() {
    let r = rig(REMOTE, json!({"mode": "localOnly"})).await;
    r.put("tea", "the owner drinks green tea", None);
    let search = r.hub.tools().into_iter().find(|t| t.contract().name == "memory_search").unwrap();
    let (error, said) = CALL_PROJECT.scope(Some(r.acme.clone()), call(search.as_ref(), json!({"query": "green tea kryptonite"}))).await;
    assert!(!error && said.contains("tea ("), "{said}");
    assert_eq!(r.remote.count(), 0, "the query of a ruled turn is not sent to the refused model");
    // Outside a project (the owner's search box) the query goes to the model in the settings, as before.
    crate::memory::http::find(&r.hub, "green tea kryptonite").await;
    assert!(Rig::sent(&r.remote).contains("green tea kryptonite"));
}

/// The `memory_save` tool of a hub.
struct MemorySaveFor;

impl MemorySaveFor {
    fn tool(hub: &Arc<MemoryHub>) -> Arc<dyn kagent_core::tool::Tool> {
        hub.tools().into_iter().find(|t| t.contract().name == "memory_save").unwrap()
    }
}
