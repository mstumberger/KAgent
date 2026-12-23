//! Apply (local-models.md section 13D.3; security work and a migration) against the fake store (from documentation, not recorded), a
//! fake `llama-server` and the loopback `FakeRouter`, in temporary folders: files by hard link, refs only after the load test, never the
//! embedding model, the provider kept while something names it, the journal before and after each action, no secret in the run's
//! files, the store unchanged, and only the owner's click starts it.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use kagent_providers::ProviderStore;
use serde_json::{json, Value};

use super::apply::{ApplyReq, Host};
use super::fake_store::FakeStore;
use super::http::test_click;
use super::journal;
use super::run::State;
use super::tests_plan::{ollama_row, patch};
use super::super::fake_router::FakeRouter;
use super::super::pull::Refusal;
use super::super::tests::Rig;
use super::super::tests_router::{router_rig, wait_for, STAYS};
use crate::settings::Settings;

pub(crate) struct TestHost {
    pub settings: Arc<RwLock<Settings>>,
    pub providers: Arc<ProviderStore>,
    pub settings_path: PathBuf,
    pub providers_path: PathBuf,
}

#[async_trait::async_trait]
impl Host for TestHost {
    async fn write_settings(&self, patch: Value) -> Result<(), String> {
        crate::settings_apply::patch_and_save(&self.settings, &self.providers, &self.settings_path, patch, |_| {}).map(|_| ()).map_err(|e| e.2)
    }

    fn settings_file(&self) -> PathBuf {
        self.settings_path.clone()
    }

    fn providers_file(&self) -> PathBuf {
        self.providers_path.clone()
    }
}

pub(crate) struct ARig {
    pub r: Rig,
    pub fake: FakeRouter,
    pub store: FakeStore,
    pub host: Arc<TestHost>,
    pub _bins: tempfile::TempDir,
    pub _d: tempfile::TempDir,
}

pub(crate) const SECRET: &str = "sk-test-NEVER-IN-A-REPORT-4711";

/// A rig with the standard store, a loopback Ollama provider, a cloud provider with a key, the refs of every kind, a profile that names
/// a model, and a router (a fake binary and the fake HTTP) that knows the predicted ids of the targets.
pub(crate) async fn apply_rig() -> ARig {
    let (mut r, fake, _log, bins) = router_rig(STAYS, &[], Duration::ZERO).await;
    let d = tempfile::tempdir().unwrap();
    let store = FakeStore::new(d.path());
    store.standard();
    {
        let m = Arc::get_mut(&mut r.lm).unwrap();
        m.migrations.cfg.store = Some(vec![store.folder.clone()]);
        m.migrations.cfg.poll = Duration::from_millis(20);
        m.migrations.cfg.load_wait = Duration::from_secs(5);
    }
    r.providers.add_from_template("ollama", None, Some("http://127.0.0.1:11434/v1".into()), None, Default::default(), None).unwrap();
    let mut vision = ollama_row("qwen2.5vl:7b", None);
    vision.roles = vec!["chat".into(), "vision".into()];
    vision.config.supports_image = Some(true);
    r.providers.update("ollama", |p| p.models = vec![ollama_row("qwen2.5:7b-instruct", Some(16384)), vision, ollama_row("qwen4:35b", None)]).unwrap();
    r.providers.add_from_template("openai", None, None, Some(SECRET.into()), Default::default(), None).unwrap();
    patch(&r, json!({"chatModel": "ollama::qwen2.5:7b-instruct", "visionModel": "ollama::qwen2.5vl:7b", "memory": {"embeddingModel": "ollama::nomic-embed-text:latest"}}));
    let agents = r.lm.dirs.config.join("agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(agents.join("big.md"), "---\nname: big\nmodel: ollama::qwen4:35b\n---\nA profile.\n").unwrap();
    let host = Arc::new(TestHost { settings: r.settings.clone(), providers: r.providers.clone(), settings_path: r.lm.dirs.config.join("settings.json"), providers_path: r._dir.path().join("providers.json") });
    let p = r.lm.migrate_preview(None).await;
    for m in p.models.iter().filter_map(|m| m.preset_id.clone()) {
        fake.inner.lock().unwrap().models.insert(m, "unloaded".into());
    }
    ARig { r, fake, store, host, _bins: bins, _d: d }
}

pub(crate) async fn start(a: &ARig, copy: bool) -> Result<String, Refusal> {
    let p = a.r.lm.migrate_preview(None).await;
    a.r.lm.migrate_apply(test_click(), a.host.clone(), ApplyReq { plan_id: p.plan_id, copy, folder: None }).await
}

/// Start a run and wait until it ends; its record.
pub(crate) async fn run_through(a: &ARig, copy: bool) -> super::run::Run {
    let id = start(a, copy).await.unwrap();
    wait_for("the run to end", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
    a.r.lm.run_view(&id).unwrap()
}

pub(crate) fn setting(a: &ARig, key: &str) -> Value {
    let v = serde_json::to_value(&*a.r.settings.read().unwrap()).unwrap();
    key.split('.').fold(v, |v, k| v[k].clone())
}

pub(crate) fn report_model<'a>(run: &'a super::run::Run, name: &str) -> &'a Value {
    run.report.as_ref().unwrap().models.iter().find(|m| m["name"] == name).unwrap_or_else(|| panic!("{name}"))
}

fn blob_ino(a: &ARig, run: &super::run::Run, name: &str) -> (u64, u64) {
    let target = PathBuf::from(report_model(run, name)["target"].as_str().unwrap());
    let blobs = std::fs::canonicalize(a.store.blobs()).unwrap();
    let journal = journal::read(&a.r.lm.run_dir(&run.id).unwrap());
    let hex = journal.iter().find(|l| l.step == "file" && l.phase == "intent" && l.data["target"] == json!(target)).unwrap().data["blob"].as_str().unwrap().to_string();
    let b = std::fs::metadata(blobs.join(format!("sha256-{hex}"))).unwrap();
    let t = std::fs::symlink_metadata(&target).unwrap();
    assert_eq!((t.dev(), t.ino()), (b.dev(), b.ino()), "{name}: the target is the blob's inode");
    (t.ino(), t.nlink())
}

#[tokio::test]
async fn a_run_links_the_files_rewrites_the_refs_after_the_load_test_and_keeps_the_embedding_on_ollama() {
    let a = apply_rig().await;
    let before = a.store.snapshot();
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done, "{run:?}");
    let router = a.r.providers.kagent_router().unwrap().id;
    let q = report_model(&run, "qwen2.5:7b-instruct");
    let id = q["presetId"].as_str().unwrap().to_string();
    assert_eq!((q["result"].as_str(), q["how"].as_str(), q["loaded"].as_bool()), (Some("moved"), Some("link"), Some(true)));
    let (_, nlink) = blob_ino(&a, &run, "qwen2.5:7b-instruct");
    assert_eq!(nlink, 2);
    blob_ino(&a, &run, "qwen4:35b");
    assert_eq!(setting(&a, "chatModel"), json!(format!("{router}::{id}")));
    assert_eq!(setting(&a, "visionModel"), json!(format!("{router}::{}", report_model(&run, "qwen2.5vl:7b")["presetId"].as_str().unwrap())));
    assert_eq!(setting(&a, "memory.embeddingModel"), json!("ollama::nomic-embed-text:latest"), "never the embedding model");
    let profile = std::fs::read_to_string(a.r.lm.dirs.config.join("agents/big.md")).unwrap();
    assert!(profile.contains(&format!("model: {router}::{}", report_model(&run, "qwen4:35b")["presetId"].as_str().unwrap())), "{profile}");
    // The embedding model still names the Ollama provider: it stays on, and the report says why.
    let prov = &run.report.as_ref().unwrap().providers[0];
    assert_eq!((prov["id"].as_str(), prov["disabled"].as_bool()), (Some("ollama"), Some(false)));
    assert!(prov["keptBy"].to_string().contains("memory.embeddingModel"), "{prov}");
    assert!(a.r.providers.provider("ollama").unwrap().enabled);
    // Each model was loaded, given one token of chat when it chats, and let go.
    let seen: Vec<String> = a.fake.seen().into_iter().map(|(w, _)| w).collect();
    assert!(seen.iter().filter(|w| *w == "POST /models/load").count() >= 3, "{seen:?}");
    assert!(a.fake.bodies().iter().all(|b| b["max_tokens"] == 1));
    assert_eq!(a.fake.status(&id).as_deref(), Some("unloaded"));
    // Nothing in Ollama's store was written, renamed or removed.
    assert_eq!(a.store.snapshot(), before);
    // The run folder is private, the lock is gone, each intent has its outcome, the shards lookup knows the files.
    let dir = a.r.lm.run_dir(&run.id).unwrap();
    assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    for f in ["plan.json", "journal.jsonl", "report.json", "backup/providers.json", "backup/agents/big.md"] {
        assert_eq!(std::fs::metadata(dir.join(f)).unwrap_or_else(|_| panic!("{f}")).permissions().mode() & 0o777, 0o600, "{f}");
    }
    assert!(!journal::root(&a.r.lm.dirs.data).join(journal::LOCK).exists());
    let lines = journal::read(&dir);
    for l in lines.iter().filter(|l| l.phase == "intent" && l.step != "begin") {
        assert!(journal::outcome(&lines, l.seq).is_some(), "{l:?} has no outcome");
    }
    assert_eq!(lines.last().unwrap().step, "end");
    assert!(a.r.lm.known_files().iter().any(|k| k.path == Path::new(q["target"].as_str().unwrap())));
    assert!(run.report.as_ref().unwrap().restore.iter().any(|c| c.starts_with("cp -p ") && c.contains("backup/providers.json")));
}

#[tokio::test]
async fn a_model_the_router_cannot_load_keeps_every_reference_on_ollama() {
    let a = apply_rig().await;
    let p = a.r.lm.migrate_preview(None).await;
    let id = p.models.iter().find(|m| m.name == "qwen2.5:7b-instruct").unwrap().preset_id.clone().unwrap();
    a.fake.fail_load(&id);
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done);
    let q = report_model(&run, "qwen2.5:7b-instruct");
    assert_eq!((q["result"].as_str(), q["loaded"].as_bool()), (Some("kept"), Some(false)));
    assert!(q["reason"].as_str().unwrap().contains("merged projector"), "{q}");
    assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"));
    let r = run.report.as_ref().unwrap().refs.iter().find(|r| r["at"] == "chatModel").unwrap().clone();
    assert_eq!(r["result"], "kept");
    // The other models moved.
    assert_eq!(report_model(&run, "qwen4:35b")["result"], "moved");
}

#[tokio::test]
async fn without_llama_server_the_files_are_ready_and_no_reference_changes() {
    let mut a = apply_rig().await;
    {
        let m = Arc::get_mut(&mut a.r.lm).unwrap();
        m.router_cfg.bin = None;
    }
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::FilesOnly, "{run:?}");
    assert!(run.error.as_deref().unwrap().contains("install llama-server"));
    blob_ino(&a, &run, "qwen2.5:7b-instruct");
    assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"));
}

pub(crate) fn exdev(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from_raw_os_error(18))
}

#[tokio::test]
async fn a_link_on_another_file_system_is_copied_only_with_the_tick() {
    let mut a = apply_rig().await;
    Arc::get_mut(&mut a.r.lm).unwrap().migrations.cfg.link = exdev;
    let before = a.store.snapshot();
    let run = run_through(&a, false).await;
    let q = report_model(&run, "qwen2.5:7b-instruct");
    assert_eq!(q["result"], "kept");
    assert!(q["reason"].as_str().unwrap().contains("copying was not allowed"), "{q}");
    assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"));
    assert!(!PathBuf::from(q["target"].as_str().unwrap()).exists());
    let run = run_through(&a, true).await;
    let q = report_model(&run, "qwen2.5:7b-instruct");
    assert_eq!((q["result"].as_str(), q["how"].as_str()), (Some("moved"), Some("copy")), "{q}");
    let t = std::fs::metadata(q["target"].as_str().unwrap()).unwrap();
    assert_eq!(t.nlink(), 1, "a copy is a file of its own");
    assert!(setting(&a, "chatModel").as_str().unwrap().ends_with(q["presetId"].as_str().unwrap()));
    assert_eq!(a.store.snapshot(), before);
}

#[tokio::test]
async fn a_changed_preview_and_a_second_run_are_refused_and_cancel_stops_before_the_refs() {
    let a = apply_rig().await;
    let wrong = a.r.lm.migrate_apply(test_click(), a.host.clone(), ApplyReq { plan_id: "0".repeat(64), copy: false, folder: None }).await;
    assert!(matches!(wrong, Err(Refusal::Conflict(m)) if m.contains("something changed since the preview")));
    a.fake.hold();
    let id = start(&a, false).await.unwrap();
    wait_for("a load to wait", || a.fake.seen().iter().any(|(w, _)| w == "POST /models/load")).await;
    assert!(matches!(start(&a, false).await, Err(Refusal::Conflict(m)) if m == "a migration is running"));
    a.r.lm.migrate_cancel(&id).unwrap();
    for _ in 0..10 {
        a.fake.release();
    }
    wait_for("the run to end", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
    let run = a.r.lm.run_view(&id).unwrap();
    assert_eq!(run.state, State::Cancelled);
    assert_eq!(setting(&a, "chatModel"), json!("ollama::qwen2.5:7b-instruct"));
    assert!(matches!(a.r.lm.migrate_cancel(&id), Err(Refusal::Conflict(_))));
    assert!(!journal::root(&a.r.lm.dirs.data).join(journal::LOCK).exists());
}

#[tokio::test]
async fn no_secret_reaches_the_journal_the_report_the_plan_or_an_event() {
    let a = apply_rig().await;
    let mut events = a.r.events.resubscribe();
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done);
    let router_key = std::fs::read_to_string(a.r.lm.key_file()).unwrap();
    assert!(!router_key.trim().is_empty());
    let dir = a.r.lm.run_dir(&run.id).unwrap();
    for f in ["plan.json", "journal.jsonl", "report.json"] {
        let text = std::fs::read_to_string(dir.join(f)).unwrap();
        assert!(!text.contains(SECRET) && !text.contains(router_key.trim()), "{f} holds a secret");
    }
    let mut seen = 0;
    while let Ok(e) = events.try_recv() {
        let text = serde_json::to_string(&e).unwrap();
        assert!(!text.contains(SECRET) && !text.contains(router_key.trim()), "an event holds a secret");
        seen += 1;
    }
    assert!(seen > 0);
    let view = serde_json::to_string(&a.r.lm.run_view(&run.id).unwrap()).unwrap();
    assert!(!view.contains(SECRET));
    // The backup may hold the key (it is the owner's file as it was): private, and only there.
    let backup = dir.join("backup/providers.json");
    assert!(std::fs::read_to_string(&backup).unwrap().contains(SECRET));
    assert_eq!(std::fs::metadata(&backup).unwrap().permissions().mode() & 0o777, 0o600);
}

/// The source files of the daemon, without the tests.
fn sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let rel = p.strip_prefix(&root).unwrap().display().to_string();
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                if !name.starts_with("tests") && !name.ends_with("_tests.rs") && name != "fake_store.rs" {
                    out.push((rel, std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
    }
    out
}

#[test]
fn only_the_owners_routes_make_the_click_that_starts_or_undoes_a_run() {
    let mut makers = Vec::new();
    let mut callers = Vec::new();
    for (rel, text) in sources() {
        let code = text.split("#[cfg(test)]").next().unwrap_or("");
        if code.contains("OwnerClick(())") {
            makers.push(rel.clone());
        }
        if code.contains(".migrate_apply(") || code.contains(".migrate_undo(") || code.contains(".migrate_continue(") || code.contains(".migrate_delete_backup(") {
            callers.push(rel.clone());
        }
        // No tool, settings key, agent route or MCP route names the migration's routes or its core.
        if rel.starts_with("tools/") || rel.starts_with("agent_api/") || rel.starts_with("mcp") || rel.contains("settings") {
            assert!(!text.contains("local-models/migrate") && !text.contains("migrate_apply") && !text.contains("migrate_undo") && !text.contains("migrate_delete_backup"), "{rel} reaches the migration");
        }
    }
    assert_eq!(makers, ["local_models/migrate/http.rs"]);
    assert!(callers.iter().all(|c| c == "local_models/migrate/http.rs"), "{callers:?}");
    // The routes are in the owner's API table (the route walk probes each with no token, an agent token and a run token at execution).
    let server = include_str!("../../server.rs");
    let table = &server[server.find("let api_routes = Router::new()").unwrap()..server.find(".fallback(api_not_found);").unwrap()];
    assert!(table.contains("\"/local-models/migrate\"") && table.contains("\"/local-models/migrate/{id}/cancel\""));
}
