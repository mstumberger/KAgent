//! resources.md section 5: a made-up `/proc` and `nvidia-smi`, a fake owner's router and the fake Ollama. No GPU, no llama-server and
//! no network beyond loopback.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::machine::Machine;
use super::sleeper::Sleeper;
use super::{Held, Sources};
use crate::local_models::keeper::Keeper;
use crate::local_models::tests::{gpu, rig as lm_rig, Rig as LmRig};

struct NoModel;

#[async_trait]
impl ModelClient for NoModel {
    async fn complete(&self, _: ModelRequest, _: mpsc::UnboundedSender<ModelDelta>, _: CancellationToken) -> anyhow::Result<ModelResponse> {
        anyhow::bail!("no model in this test")
    }
}

#[derive(Default)]
struct Inner {
    models: BTreeMap<String, &'static str>,
    busy: Vec<String>,
    fail: Vec<String>,
    /// What `/slots` answers instead of the slots: a status and a body.
    slots_answer: Option<(u16, Value)>,
    seen: Vec<String>,
    role: &'static str,
}

type Shared = Arc<Mutex<Inner>>;

/// A router as observed: `/props` says its role, `/models` a status per model, `/slots` and unload per model.
async fn fake_router(role: &'static str) -> (String, Shared) {
    let shared: Shared = Arc::new(Mutex::new(Inner { role, ..Default::default() }));
    let app = Router::new()
        .route("/props", get(|State(s): State<Shared>| async move {
            let mut s = s.lock().unwrap();
            s.seen.push("props".into());
            Json(json!({"role": s.role}))
        }))
        .route("/models", get(|State(s): State<Shared>| async move {
            let mut s = s.lock().unwrap();
            s.seen.push("models".into());
            Json(json!({"data": s.models.iter().map(|(id, st)| json!({"id": id, "status": {"value": st}})).collect::<Vec<_>>()}))
        }))
        .route("/slots", get(|State(s): State<Shared>, Query(q): Query<BTreeMap<String, String>>| async move {
            let mut s = s.lock().unwrap();
            let model = q.get("model").cloned().unwrap_or_default();
            s.seen.push(format!("slots {model}"));
            if let Some((status, body)) = s.slots_answer.clone() {
                return (StatusCode::from_u16(status).unwrap(), Json(body)).into_response();
            }
            Json(json!([{"id": 0, "is_processing": s.busy.contains(&model)}])).into_response()
        }))
        .route("/models/unload", post(|State(s): State<Shared>, Json(body): Json<Value>| async move {
            let mut s = s.lock().unwrap();
            let model = body["model"].as_str().unwrap_or("").to_string();
            s.seen.push(format!("unload {model}"));
            if s.fail.contains(&model) {
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": {"message": "cannot stop it"}}))).into_response() as Response;
            }
            s.models.insert(model, "unloaded");
            Json(json!({"success": true})).into_response()
        }))
        .with_state(shared.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.ok() });
    (base, shared)
}

fn process(root: &Path, pid: u32, ppid: u32, args: &[&str], rss_kb: u64, swap_kb: u64) {
    let dir = root.join(pid.to_string());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("stat"), format!("{pid} (llama-server) S {ppid} 1")).unwrap();
    std::fs::write(dir.join("cmdline"), args.join("\0")).unwrap();
    std::fs::write(dir.join("status"), format!("Name:\tllama-server\nVmRSS:\t{rss_kb} kB\nVmSwap:\t{swap_kb} kB\n")).unwrap();
}

struct Rig {
    sources: Sources,
    router: Shared,
    lm: LmRig,
    proc_dir: tempfile::TempDir,
    _sessions: tempfile::TempDir,
}

/// The owner's router at `<port>` (pid 100, its models 101 and 102 by `--alias`), provider "lamma" of the template `custom`.
async fn rig() -> Rig {
    let lm = lm_rig(gpu(24_000, 4_000), 64_000).await;
    let (base, router) = fake_router("router").await;
    router.lock().unwrap().models = [("big".to_string(), "loaded"), ("small".to_string(), "loaded"), ("cold".to_string(), "unloaded")].into();
    lm.providers.add_from_template("custom", Some("lamma".into()), Some(format!("{base}/v1")), None, Default::default(), None).unwrap();

    let proc_dir = tempfile::tempdir().unwrap();
    let root = proc_dir.path();
    let port: u16 = base.rsplit(':').next().unwrap().parse().unwrap();
    std::fs::write(root.join("meminfo"), "MemAvailable: 20480000 kB\nSwapTotal: 8192000 kB\nSwapFree: 6144000 kB\n").unwrap();
    process(root, 100, 1, &["/x/llama-server", "--models-preset", "p.ini"], 10_240, 0);
    process(root, 101, 100, &["/x/llama-server", "--alias", "big"], 4_096_000, 204_800);
    process(root, 102, 100, &["/x/llama-server", "--alias", "small"], 1_024_000, 0);
    std::fs::create_dir_all(root.join("net")).unwrap();
    std::fs::write(root.join("net/tcp"), format!("header\n 0: 0100007F:{port:04X} 00000000:0000 0A 0 0 0 0 0 777\n")).unwrap();
    std::fs::create_dir_all(root.join("100/fd")).unwrap();
    std::os::unix::fs::symlink("socket:[777]", root.join("100/fd/3")).unwrap();

    let state = router.clone();
    let smi = Arc::new(move |query: &str| {
        let s = state.lock().unwrap();
        let loaded = |m: &str| s.models.get(m) == Some(&"loaded");
        let apps = [(101, "big", 18_000), (102, "small", 3_000)].into_iter().filter(|a| loaded(a.1));
        Some(if query.starts_with("--query-gpu") {
            format!("NVIDIA RTX, 24000, {}\n", 2_000 + apps.map(|a| a.2).sum::<u64>())
        } else {
            apps.map(|a| format!("{}, {}\n", a.0, a.2)).collect()
        })
    });

    let sessions = tempfile::tempdir().unwrap();
    let cfg = AgentConfig { model_ref: "p::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let (events, _) = broadcast::channel(16);
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(NoModel),
        tools: Arc::new(ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: SessionStore::new(sessions.path()).unwrap(),
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    let sources = Sources { local_models: lm.lm.clone(), providers: lm.providers.clone(), keeper: Keeper::system(lm.settings.clone()), agent, machine: Machine { proc_root: root.to_path_buf(), smi: Some(smi) } };
    Rig { sources, router, lm, proc_dir, _sessions: sessions }
}

impl Rig {
    fn seen(&self) -> Vec<String> {
        self.router.lock().unwrap().seen.clone()
    }

    fn provider(&self) -> String {
        self.lm.providers.providers().providers.keys().find(|k| k.starts_with("custom") || k.contains("lamma")).cloned().unwrap()
    }
}

fn find<'a>(held: &'a [Held], name: &str) -> &'a Held {
    held.iter().find(|h| h.name == name).unwrap_or_else(|| panic!("no {name} in {held:?}"))
}

#[tokio::test]
async fn a_reading_lists_what_is_held_with_measured_numbers_and_loads_nothing() {
    let r = rig().await;
    let reading = r.sources.read().await;
    let big = find(&reading.held, "big");
    assert_eq!((big.kind, big.gpu_mb, big.ram_mb, big.swap_mb, big.freeable, big.busy), ("router", Some(18_000), Some(4_000), Some(200), true, false));
    assert!(!reading.held.iter().any(|h| h.name == "cold"), "a model that is not loaded holds nothing");
    let daemon = find(&reading.held, "KAgent's daemon");
    assert_eq!((daemon.freeable, daemon.ram_mb), (false, None), "a number that cannot be read is null, never 0");
    assert_eq!((reading.gpus[0].used_mb, reading.gpus[0].total_mb), (23_000, 24_000));
    assert_eq!(reading.others.gpu_mb, Some(2_000), "everything else is only a sum");
    assert_eq!((reading.memory.swap_used_mb, reading.memory.swap_total_mb, reading.memory.available_mb), (Some(2_000), Some(8_000), Some(20_000)));
    assert_eq!(reading.others.swap_mb, Some(1_800));
    assert!(r.seen().iter().all(|s| s == "props" || s == "models"), "no slot question, no load: {:?}", r.seen());
}

#[tokio::test]
async fn an_unknown_server_and_a_non_loopback_address_are_never_contacted() {
    let r = rig().await;
    let (named, named_seen) = fake_router("router").await;
    let (plain, plain_seen) = fake_router("model").await;
    let (_, stranger_seen) = fake_router("router").await;
    // A name that is this machine but no loopback literal is not asked anything.
    let named = named.replace("127.0.0.1", "router.localhost");
    r.lm.providers.add_from_template("custom", Some("named".into()), Some(format!("{named}/v1")), None, Default::default(), None).unwrap();
    r.lm.providers.add_from_template("custom", Some("plain".into()), Some(format!("{plain}/v1")), None, Default::default(), None).unwrap();
    r.sources.read().await;
    assert!(named_seen.lock().unwrap().seen.is_empty() && stranger_seen.lock().unwrap().seen.is_empty());
    assert_eq!(plain_seen.lock().unwrap().seen, ["props"], "a server that is no router is asked its role and nothing else");
}

#[tokio::test]
async fn free_unloads_what_is_idle_skips_a_processing_slot_and_force_takes_it() {
    let r = rig().await;
    r.router.lock().unwrap().busy = vec!["small".into()];
    let o = r.sources.free(false).await;
    assert_eq!(o.freed.iter().map(|f| (f.name.as_str(), f.gpu_mb, f.swap_mb)).collect::<Vec<_>>(), [("big", Some(18_000), Some(200))]);
    assert_eq!(o.skipped.iter().map(|s| (s.name.as_str(), s.why.as_str())).collect::<Vec<_>>(), [("small", "it is processing a request")]);
    assert_eq!((o.before.gpus[0].used_mb, o.after.gpus[0].used_mb), (23_000, 5_000), "measured before and after");
    let seen = r.seen();
    assert!(!seen.iter().any(|s| s == "unload small" || s == "slots cold"), "{seen:?}");
    let forced = r.sources.free(true).await;
    assert_eq!(forced.freed.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["small"]);
    assert!(forced.skipped.is_empty() && forced.failed.is_empty());
}

#[tokio::test]
async fn a_request_in_flight_is_busy_and_one_failure_does_not_stop_the_rest() {
    let r = rig().await;
    let counted = r.lm.providers.in_flight.begin(&r.provider(), "big");
    let o = r.sources.free(false).await;
    assert_eq!(o.skipped.iter().map(|s| s.why.as_str()).collect::<Vec<_>>(), ["a request is in flight"]);
    assert_eq!(o.freed.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["small"]);
    drop(counted);
    r.router.lock().unwrap().models.insert("small".into(), "loaded");
    r.router.lock().unwrap().fail = vec!["big".into()];
    let o = r.sources.free(false).await;
    assert_eq!(o.failed.iter().map(|f| (f.name.as_str(), f.why.as_str())).collect::<Vec<_>>(), [("big", "the router answered 500: cannot stop it")]);
    assert_eq!(o.freed.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["small"], "the other one still goes");
}

#[tokio::test]
async fn a_model_kagent_asked_ollama_for_is_let_go_and_another_is_left() {
    let r = rig().await;
    r.lm.ollama.load("qwen:7b", 4_000 * 1024 * 1024);
    r.lm.ollama.load("someones:1b", 1_000 * 1024 * 1024);
    drop(r.sources.keeper.begin(&r.lm.ollama.base, "qwen:7b", None, true));
    let held = r.sources.read().await.held;
    let own = find(&held, "qwen:7b");
    assert_eq!((own.kind, own.gpu_mb, own.ram_mb, own.swap_mb), ("ollama", Some(4_000), Some(0), None));
    assert!(!held.iter().any(|h| h.name == "someones:1b"));
    let o = r.sources.free(false).await;
    assert!(o.freed.iter().any(|f| f.name == "qwen:7b"), "{o:?}");
    assert!(!r.lm.ollama.is_loaded("qwen:7b") && r.lm.ollama.is_loaded("someones:1b"));
}

#[tokio::test]
async fn a_program_kagent_runs_that_holds_the_card_is_named_and_not_freed() {
    let mut r = rig().await;
    let me = std::process::id();
    process(r.proc_dir.path(), 500, me, &["/x/ocr-engine"], 2_048, 0);
    r.sources.machine.smi = Some(Arc::new(|q: &str| Some(if q.starts_with("--query-gpu") { "NVIDIA RTX, 24000, 900\n".into() } else { "500, 900\n999, 5\n".into() })));
    let o = r.sources.free(false).await;
    let helper = find(&o.before.held, "llama-server");
    assert_eq!((helper.kind, helper.freeable, helper.gpu_mb), ("helper", false, Some(900)));
    assert!(o.skipped.iter().any(|s| s.name == "llama-server"), "{o:?}");
    assert!(!o.before.held.iter().any(|h| h.id == "helper:999"), "a program KAgent did not start is never named");
}

#[tokio::test]
async fn only_one_run_at_a_time() {
    let r = rig().await;
    let first = r.sources.free_once(false);
    let held = r.lm.lm.freeing.try_lock().unwrap();
    assert!(first.await.is_none(), "the second run is refused (409)");
    drop(held);
    assert!(r.sources.free_once(false).await.is_some());
}

/// Owner only: an agent token is refused at the owner's door, and neither the agent routes nor a tool know the page's routes.
#[tokio::test]
async fn an_agent_token_cannot_free_anything() {
    let owner = Arc::new("owner-token".to_string());
    let app = crate::server::guard_api(Router::new().route("/api/resources/free", post(|| async { "ran" })), owner);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.ok() });
    let status = reqwest::Client::new().post(format!("{base}/api/resources/free")).bearer_auth("at_agent").send().await.unwrap().status();
    assert_eq!(status.as_u16(), 403);
    let r = crate::agent_api::tests::rig().await;
    let t = r.token("claude-code");
    for path in ["/api/agent/resources", "/api/agent/resources/free"] {
        let res = r.req(reqwest::Method::POST, path, &t).json(&json!({})).send().await.unwrap();
        assert_eq!(res.status(), 404, "{path}");
    }
}

fn sleeper(rig: &Rig) -> Arc<Sleeper> {
    Sleeper::new(rig.lm.lm.clone())
}

fn later(minutes: u64) -> Instant {
    Instant::now() + Duration::from_secs(minutes * 60)
}

#[tokio::test]
async fn a_sleeping_model_kagent_used_is_unloaded_and_others_are_left() {
    let rig = rig().await;
    let provider = rig.provider();
    rig.router.lock().unwrap().models = [("big".to_string(), "sleeping"), ("small".to_string(), "sleeping"), ("cold".to_string(), "loaded")].into();
    drop(rig.lm.providers.in_flight.begin(&provider, "big"));
    drop(rig.lm.providers.in_flight.begin(&provider, "cold"));
    let sleeper = sleeper(&rig);
    assert!(sleeper.run_due(later(9)).await.is_empty(), "not idle for idleMinutes (10) yet");
    assert!(rig.router.lock().unwrap().seen.is_empty(), "nothing is asked before that");
    assert_eq!(sleeper.run_due(later(11)).await, ["big"], "small was never asked for and cold is loaded");
    let seen = rig.router.lock().unwrap().seen.clone();
    assert_eq!(seen.iter().filter(|s| s.starts_with("unload")).collect::<Vec<_>>(), ["unload big"]);
    assert!(!seen.iter().any(|s| s.starts_with("slots")), "never /slots: {seen:?}");
    // cold is still in memory: looked at again in five minutes, and unloaded once it sleeps.
    assert!(sleeper.next().is_some());
    rig.router.lock().unwrap().models.insert("cold".into(), "sleeping");
    assert_eq!(sleeper.run_due(later(17)).await, ["cold"]);
    assert_eq!(sleeper.next(), None, "nothing tracked, no timer");
}

#[tokio::test]
async fn no_unload_while_a_request_is_in_flight_nor_with_unloading_off_and_no_timer_without_a_use() {
    let rig = rig().await;
    let provider = rig.provider();
    rig.router.lock().unwrap().models = [("big".to_string(), "sleeping")].into();
    let sleeper = sleeper(&rig);
    assert_eq!(sleeper.next(), None, "nothing tracked, no timer");
    assert!(sleeper.run_due(later(60)).await.is_empty());
    assert!(rig.router.lock().unwrap().seen.is_empty(), "nothing tracked, nothing asked");
    let request = rig.lm.providers.in_flight.begin(&provider, "big");
    assert!(sleeper.run_due(later(11)).await.is_empty());
    assert!(!rig.router.lock().unwrap().seen.iter().any(|s| s.starts_with("unload")));
    drop(request);
    rig.lm.settings.write().unwrap().extra.insert("footprint".into(), json!({"unloadIdle": false}));
    assert!(sleeper.run_due(later(30)).await.is_empty());
    assert_eq!(sleeper.next(), None, "with unloading off nothing is kept to look at");
}

#[tokio::test]
async fn a_sleeping_model_is_listed_not_busy_and_free_lets_it_go() {
    let rig = rig().await;
    rig.router.lock().unwrap().models = [("big".to_string(), "sleeping")].into();
    let reading = rig.sources.read().await;
    let big = find(&reading.held, "big");
    assert_eq!((big.state.as_str(), big.busy, big.freeable, big.swap_mb), ("sleeping", false, true, Some(200)));
    let outcome = rig.sources.free(false).await;
    assert_eq!(outcome.freed.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["big"]);
    assert!(!rig.router.lock().unwrap().seen.iter().any(|s| s.starts_with("slots")));
}

#[tokio::test]
async fn slots_that_cannot_be_read_are_not_idle_and_only_force_frees() {
    for answer in [(501, json!({"error": {"message": "slots are disabled"}})), (200, json!({"slots": "none"}))] {
        let rig = rig().await;
        rig.router.lock().unwrap().slots_answer = Some(answer.clone());
        let outcome = rig.sources.free(false).await;
        assert!(outcome.freed.is_empty(), "{answer:?}: {outcome:?}");
        assert_eq!(outcome.skipped.iter().filter(|n| n.why == "KAgent cannot tell whether it is in use").count(), 2, "{answer:?}: {outcome:?}");
        assert!(!rig.router.lock().unwrap().seen.iter().any(|s| s.starts_with("unload")));
        assert_eq!(rig.sources.free(true).await.freed.len(), 2, "force still frees");
    }
}
