//! The slot, the folder and the restart of a run (training.md section 3).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use tokio_util::sync::CancellationToken;

use super::types::tests::test_config;
use super::types::{Pause, RunState, Stage};
use super::*;
use crate::local_models::pull::Refusal;

pub(crate) struct Rig {
    pub dir: tempfile::TempDir,
    pub t: Arc<Training>,
    pub teacher: Arc<Scripted>,
    pub host: Arc<FakeHost>,
}

/// The local runtime of a test: what is loaded, the card, the clock, and what was registered.
pub(crate) struct FakeHost {
    pub loaded: Mutex<Vec<String>>,
    pub vram: Mutex<Option<(u64, u64)>>,
    pub now: Mutex<chrono::DateTime<chrono::Local>>,
    pub models: std::path::PathBuf,
    /// The models folder is not available (its disk is not mounted).
    pub gone: std::sync::atomic::AtomicBool,
    pub registered: Mutex<Vec<(std::path::PathBuf, String)>>,
    pub refs: Mutex<Vec<(String, String)>>,
}

#[async_trait::async_trait]
impl super::host::Host for FakeHost {
    async fn loaded(&self) -> Vec<String> {
        self.loaded.lock().unwrap().clone()
    }
    async fn vram(&self) -> Option<(u64, u64)> {
        *self.vram.lock().unwrap()
    }
    fn now(&self) -> chrono::DateTime<chrono::Local> {
        *self.now.lock().unwrap()
    }
    fn models_root(&self) -> Result<kagent_core::models_folder::ModelsRoot, String> {
        if self.gone.load(Ordering::SeqCst) {
            return Err(format!("The models folder {} is not available (nothing is there: is its disk mounted?): no model is loaded and nothing is downloaded.", self.models.display()));
        }
        crate::local_models::root::ModelsLink::at(&self.models).models_root()
    }
    async fn register(&self, path: &std::path::Path, name: &str) -> Result<super::host::Registered, String> {
        self.registered.lock().unwrap().push((path.to_path_buf(), name.to_string()));
        Ok(super::host::Registered { name: name.to_string(), model_ref: format!("ollama::{name}") })
    }
    async fn unregister(&self, path: &std::path::Path) -> Result<(), String> {
        self.registered.lock().unwrap().retain(|(p, _)| p != path);
        Ok(())
    }
    fn ref_of(&self, runtime_id: &str) -> Option<String> {
        self.refs.lock().unwrap().iter().find(|(id, _)| id == runtime_id).map(|(_, r)| r.clone())
    }
}

impl FakeHost {
    pub fn new(models: std::path::PathBuf) -> Arc<Self> {
        use chrono::TimeZone;
        Arc::new(Self { loaded: Mutex::new(Vec::new()), vram: Mutex::new(Some((12288, 11500))), now: Mutex::new(chrono::Local.with_ymd_and_hms(2026, 11, 29, 23, 30, 0).unwrap()), models, gone: Default::default(), registered: Mutex::new(Vec::new()), refs: Mutex::new(Vec::new()) })
    }
}

/// A teacher whose answers a test writes: `f(call number from 1, request)`.
pub(crate) struct Scripted {
    pub calls: AtomicU32,
    pub f: ReplyFn,
    pub seen: Mutex<Vec<ModelRequest>>,
    /// The project each request was made for (`current_project()` inside the call).
    pub projects: Mutex<Vec<Option<String>>>,
    /// The first request waits for a permit (a test holds a request in flight).
    pub hold: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
}

#[async_trait::async_trait]
impl ModelClient for Scripted {
    async fn complete(&self, request: ModelRequest, _deltas: tokio::sync::mpsc::UnboundedSender<ModelDelta>, _cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let hold = self.hold.lock().unwrap().clone();
        if let (1, Some(h)) = (n, hold) {
            h.acquire().await.unwrap().forget();
        }
        let out = (self.f)(n, &request);
        self.projects.lock().unwrap().push(kagent_core::model::current_project());
        self.seen.lock().unwrap().push(request);
        out
    }
}

impl Scripted {
    pub fn new(f: impl Fn(u32, &ModelRequest) -> anyhow::Result<ModelResponse> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { calls: AtomicU32::new(0), f: Box::new(f), seen: Mutex::new(Vec::new()), projects: Mutex::new(Vec::new()), hold: Mutex::new(None) })
    }

    pub fn count(&self) -> u32 {
        self.calls.load(Ordering::SeqCst)
    }
}

pub(crate) fn local_teacher() -> teacher::TeacherInfo {
    teacher::TeacherInfo { model_ref: "p::local".into(), name: "local".into(), tools: true, local: true, on_this_machine: true, pricing: budget::Pricing { local: true, per_million: None } }
}

pub(crate) fn rig_with(teacher: Arc<Scripted>, info: teacher::TeacherInfo) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let (events, _) = broadcast::channel(64);
    let host = FakeHost::new(dir.path().join("models"));
    let t = Training::build(dir.path(), Arc::new(RwLock::new(Settings::defaults())), providers, events, teacher.clone(), Arc::new(move |_| Ok(info.clone())), host.clone());
    Rig { dir, t, teacher, host }
}

pub(crate) fn rig() -> Rig {
    rig_with(Scripted::new(|_, _| anyhow::bail!("no teacher in this test")), local_teacher())
}

#[tokio::test]
async fn a_bad_config_makes_no_folder() {
    let r = rig();
    let mut c = test_config();
    c.name = "NO".into();
    assert!(matches!(r.t.start(c), Err(Refusal::Invalid(_))));
    assert!(r.t.store.ids().is_empty());
}

#[tokio::test]
async fn a_run_is_refused_and_nothing_is_made_when_the_models_folder_is_missing() {
    let r = rig();
    r.host.gone.store(true, Ordering::SeqCst);
    let e = r.t.start(test_config()).unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(m) if m.contains("is not available") && m.contains("nothing is downloaded")), "{e:?}");
    assert!(r.t.store.ids().is_empty(), "no run folder was made");
    assert!(r.t.child_env().unwrap_err().contains("is not available"), "the trainer gets no environment, so no base model is fetched");
    assert!(!r.dir.path().join("models").exists(), "nothing was made in the folder either");
}

#[tokio::test]
async fn a_run_that_was_going_comes_back_paused_and_waits_for_a_click() {
    let r = rig();
    let s = r.t.store.create(&test_config()).unwrap();
    r.t.update(&s.id, |s| {
        s.state = RunState::Training;
        s.stage = Some(Stage::Training);
    });
    let again = Training::build(r.dir.path(), r.t.settings.clone(), r.t.providers.clone(), r.t.events.clone(), r.teacher.clone(), r.t.teachers.clone(), r.host.clone());
    again.restore();
    let back = again.state(&s.id).unwrap();
    assert_eq!(back.state, RunState::Paused);
    assert_eq!(back.stage, Some(Stage::Training), "it continues at the stage it was in");
    assert_eq!(back.pause.unwrap().kind, "restart");
    assert!(again.live_id().is_none(), "nothing runs until the owner clicks");
}

#[tokio::test]
async fn a_paused_run_is_cancelled_and_removed_and_an_id_is_never_a_path() {
    let r = rig();
    let s = r.t.store.create(&test_config()).unwrap();
    r.t.update(&s.id, |s| {
        s.state = RunState::Paused;
        s.pause = Some(Pause::new("owner", ""));
    });
    r.t.cancel(&s.id).unwrap();
    assert_eq!(r.t.state(&s.id).unwrap().state, RunState::Cancelled);
    assert!(matches!(r.t.cancel(&s.id), Err(Refusal::Conflict(_))), "twice");
    r.t.remove(&s.id).unwrap();
    assert!(r.t.state(&s.id).is_none() && !r.t.store.run_dir(&s.id).exists());
    assert!(r.t.state("../x").is_none());
    assert!(matches!(r.t.remove("r-nothing"), Err(Refusal::Missing(_))));
}

#[tokio::test]
async fn the_overview_says_what_the_validator_has_and_what_it_lacks() {
    let r = rig();
    let none = sandbox::Probe { mechanism: None, scope: false, tried: Vec::new(), missing: Some(sandbox::MISSING.into()) };
    *r.t.validator.lock().unwrap() = Some(Arc::new(rust_check::Env { probe: none, toolchain: Err("no cargo was found".into()), require_clippy: true, compile: std::time::Duration::from_secs(1), test: std::time::Duration::from_secs(1), memory_mb: 512, tasks_max: 64, root: r.dir.path().to_path_buf() }));
    let v = r.t.overview().await;
    assert_eq!(v["validator"]["available"], false);
    assert!(v["validator"]["sandbox"]["missing"].as_str().unwrap().contains("bubblewrap"));
    assert_eq!(v["validator"]["cargoMissing"], "no cargo was found");
    assert_eq!((v["window"]["from"].as_str(), v["window"]["to"].as_str()), (Some("23:00"), Some("07:00")));
}

/// No tool of the agent starts, resumes or changes a run: the module is named only by the daemon's wiring, the routes, the settings and the
/// model library's "trained here" tag (training.md section 1).
#[test]
fn no_tool_reaches_the_training_module() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    walk(&root.join("src"), &mut files);
    walk(&root.join("../kagent-core/src"), &mut files);
    let allowed = ["src/training/", "src/main.rs", "src/app_state.rs", "src/boot/services.rs", "src/server.rs", "src/settings.rs", "src/settings_tool/keys.rs", "src/settings_tool/tests.rs", "src/local_models/library.rs", "src/ui.rs"];
    let mut offenders = Vec::new();
    for f in files {
        let rel = f.strip_prefix(root).unwrap_or(&f).display().to_string();
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        if (text.contains("training::") || text.contains("Training::")) && !allowed.iter().any(|a| rel.starts_with(a) || rel == *a) {
            offenders.push(rel);
        }
    }
    assert!(offenders.is_empty(), "these files name the training module: {offenders:?}");
    // And no tool is called anything like it.
    let tools = std::fs::read_to_string(root.join("../kagent-core/src/tools/mod.rs")).unwrap_or_default();
    assert!(!tools.contains("\"training"), "a tool named training");
}

type ReplyFn = Box<dyn Fn(u32, &ModelRequest) -> anyhow::Result<ModelResponse> + Send + Sync>;
