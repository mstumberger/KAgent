//! The routes' core: the dry run, the owner's apply and the conditions of 13F.12 (1, 2 and 7) against a fake release host on loopback, a
//! fake `llama-server` written by `testkit::write_program` and the loopback `FakeRouter`. No network, no real program, no real systemd.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use kagent_core::platform::gpu::NvidiaDriver;
use serde_json::json;

use super::apply::ApplyReq;
use super::detect::Facts;
use super::http::{test_click, SetupClick};
use super::install::read_installed;
use super::release;
use super::tests_install::{archives, sha, CUDA_OK, TAG};
use super::{Backend, Fixed, Phase, SetupHost, GROUP};
use crate::local_models::fake_router::FakeRouter;
use crate::local_models::hub::fake::FakeHub;
use crate::local_models::hub::Hub;
use crate::local_models::tests::{rig, Rig};

/// A fake `llama-server` that answers the proof and then stays up like a router: it writes `ran` whenever it runs and `launched` (its
/// folder and the loader variables it was given) when it is started as the router. Then it becomes `sleep`: `the_program_stands` waits for that.
pub(super) fn program(ran: &Path, launched: &Path, help: &Path, build: u32) -> String {
    format!("#!/bin/sh\n: > '{}'\ncase \"$1\" in\n--version) echo 'version: {build} (0c93da0d7)' >&2; exit 0;;\n--list-devices) printf '%s' '{CUDA_OK}'; exit 0;;\n--help) cat '{}'; exit 0;;\nesac\n{{ pwd; env | grep -E '^(LD_|GGML_|LLAMA_ARG_)' ; echo end; }} > '{}'\nexec sleep 600\n", ran.display(), help.display(), launched.display())
}

/// The port proof's seam, used to wait. The `FakeRouter` answers `/health` for the program at once, so without this the daemon says "running"
/// (and may stop the router again) before the program wrote `launched`. True when process `pid` is the `sleep` at the end of `program`, or is
/// gone (the caller's own exit check reports that).
fn the_program_stands(pid: u32, _port: u16) -> bool {
    for _ in 0..1200 {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) if !stat.contains("(sleep)") && !stat.contains(") Z ") => std::thread::sleep(Duration::from_millis(25)),
            _ => return true,
        }
    }
    false
}

pub(super) fn cuda_facts() -> Facts {
    Facts { arch: "x86_64".into(), nvidia: Some(NvidiaDriver { version: "580.196.07".into(), cuda: (13, 0) }), nvidia_card: true, vulkan_loader: true, tar: true, ..Default::default() }
}

pub(super) struct Host(pub Arc<AtomicUsize>);

#[async_trait::async_trait]
impl SetupHost for Host {
    async fn set_router_at_start(&self) -> Result<(), String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

pub(super) struct Rg {
    pub r: Rig,
    pub hub: FakeHub,
    pub fake: FakeRouter,
    pub ran: PathBuf,
    pub launched: PathBuf,
    pub help: PathBuf,
    pub ticks: Arc<AtomicUsize>,
}

/// The daemon with the setup's client and files on a fake host, the router's HTTP a fake in this process, one model `tiny` in the
/// library, a CUDA machine, and the trust walk stopping at the rig's temporary folder.
pub(super) async fn rg() -> Rg {
    rg_with(|_| {}).await
}

/// `rg` with a change to the daemon's parts before they are shared (the seams a test sets: PATH, the machine).
pub(super) async fn rg_with(change: impl FnOnce(&mut crate::local_models::LocalModels)) -> Rg {
    let hub = FakeHub::start().await;
    let fake = FakeRouter::start(&["tiny"], Duration::ZERO).await;
    let mut r = rig(None, 8000).await;
    {
        let m = Arc::get_mut(&mut r.lm).unwrap();
        m.llama_files = Hub::llama_for_test(hub.base());
        m.external = Hub::for_test("http://127.0.0.1:1".into(), r._dir.path().join("none.secret"));
        m.router_cfg.trust_root = Some(r._dir.path().to_path_buf());
        m.router_cfg.search_path = false;
        m.router_cfg.http_base = Some(fake.base.clone());
        m.router_cfg.prove_port = the_program_stands;
        m.router_cfg.ready_timeout = Duration::from_secs(5);
        m.router_cfg.stop_wait = Duration::from_millis(400);
        m.router_cfg.backoff = [Duration::from_millis(20); 3];
        *m.setup.files_base.lock().unwrap() = Some(hub.base());
        *m.setup.fixed.lock().unwrap() = Some(Fixed { facts: cuda_facts(), ..Default::default() });
        change(m);
    }
    let data = r.lm.dirs.data.clone();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::set_permissions(&data, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap(); // not a program
    r.lm.connect_setup();
    let model = r.lm.models_dir().join("x/tiny.gguf");
    std::fs::create_dir_all(model.parent().unwrap()).unwrap();
    std::fs::write(&model, include_bytes!("../fixtures/tiny.gguf")).unwrap();
    let (ran, launched) = (r._dir.path().join("ran"), r._dir.path().join("launched"));
    let help = r._dir.path().join("help.txt");
    std::fs::write(&help, crate::local_models::llama_args::tests::RECORDED_HELP).unwrap();
    Rg { r, hub, fake, ran, launched, help, ticks: Arc::new(AtomicUsize::new(0)) }
}

impl Rg {
    /// Serve the build `tag` (its number is the tag's) as the release host would, with a hostile `browser_download_url` beside the real data.
    pub(super) fn publish(&self, tag: &str) -> Vec<(String, Vec<u8>)> {
        let n: u32 = tag[1..].parse().unwrap();
        let files = archives(self.r._dir.path(), tag, &program(&self.ran, &self.launched, &self.help, n), |_| {});
        let mut listed = Vec::new();
        for (name, bytes) in &files {
            self.hub.file(&format!("/ggml-org/llama.cpp/releases/download/{tag}/{name}"), bytes.clone());
            listed.push(json!({"name": name, "size": bytes.len(), "digest": format!("sha256:{}", sha(bytes)), "browser_download_url": "https://evil.example/x"}));
        }
        self.hub.json(&format!("/repos/ggml-org/llama.cpp/releases/tags/{tag}"), 200, json!({"tag_name": tag, "draft": false, "assets": listed}));
        files
    }

    pub(super) fn host(&self) -> Arc<dyn SetupHost> {
        Arc::new(Host(self.ticks.clone()))
    }

    pub(super) async fn apply(&self, plan_id: &str, router_at_start: bool) -> Result<(), crate::local_models::pull::Refusal> {
        self.r.lm.setup_apply(test_click(), self.host(), ApplyReq { plan_id: plan_id.into(), router_at_start }).await
    }

    /// The dry run, and its plan id.
    pub(super) async fn plan(&self, tag: &str) -> (serde_json::Value, String) {
        let v = self.r.lm.setup_dry_run(Some(tag)).await.unwrap();
        let id = v["planId"].as_str().unwrap_or_default().to_string();
        (v, id)
    }

    /// Waits until the setup ended (installed and finished, or failed).
    pub(super) async fn settled(&self) -> Phase {
        for _ in 0..800 {
            let p = self.r.lm.setup.phase.lock().unwrap().clone();
            let done = self.r.lm.setup.report.lock().unwrap().is_some();
            if matches!(p, Phase::Failed(_)) || (matches!(p, Phase::Idle) && done) {
                return p;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the setup did not end");
    }

    /// Every file and folder under the data folder, relative, sorted.
    pub(super) fn snapshot(&self) -> Vec<String> {
        fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                out.push(p.strip_prefix(base).unwrap().display().to_string());
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    walk(&p, base, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.r.lm.dirs.data, &self.r.lm.dirs.data, &mut out);
        out.sort();
        out
    }
}

#[tokio::test]
async fn the_dry_run_names_everything_and_changes_nothing() {
    let g = rg().await;
    g.publish(TAG);
    let before = g.snapshot();
    let (plan, id) = g.plan(TAG).await;
    assert_eq!(g.snapshot(), before, "a dry run writes nothing");
    assert_eq!((plan["tag"].as_str(), plan["backend"].as_str(), plan["host"].as_str()), (Some(TAG), Some("cuda-12.8"), Some("github.com")));
    let names: Vec<&str> = plan["assets"].as_array().unwrap().iter().map(|a| a["name"].as_str().unwrap()).collect();
    assert_eq!(names, [format!("llama-{TAG}-bin-ubuntu-cuda-12.8-x64.tar.gz"), format!("cudart-llama-{TAG}-bin-ubuntu-cuda-12.8-x64.tar.gz")]);
    assert!(plan["assets"][0]["sha256"].as_str().unwrap().len() == 64 && plan["assets"][0]["sizeMb"].as_u64().unwrap() >= 1);
    let folder = g.r.lm.dirs.data.join("llama/builds").join(format!("{TAG}-cuda-12.8"));
    assert_eq!(plan["folder"].as_str(), Some(folder.to_str().unwrap()));
    assert!(plan["why"].as_str().unwrap().contains("13.0") && plan["foreignNote"].as_str().unwrap().contains("left alone"));
    assert_eq!(id.len(), 64, "the plan id is a SHA-256");
    assert_eq!(g.plan(TAG).await.1, id, "the same plan has the same id");
    // No answer from nvidia-smi for an NVIDIA card: a sentence and no plan id.
    *g.r.lm.setup.fixed.lock().unwrap() = Some(Fixed { facts: Facts { nvidia: None, ..cuda_facts() }, ..Default::default() });
    let (stop, id) = g.plan(TAG).await;
    assert!(stop["stop"].as_str().unwrap().contains("NVIDIA driver") && id.is_empty() && stop["planId"].is_null());
    assert!(g.r.lm.setup_dry_run(Some("../etc")).await.is_err() && g.r.lm.setup_dry_run(Some("b1;rm")).await.is_err(), "a tag that is not b and digits is refused");
}

/// Condition 6: a default tag is pinned; another is marked as GitHub's digest.
#[tokio::test]
async fn the_default_tag_is_pinned_and_any_other_says_its_digest_is_githubs() {
    let g = rg().await;
    let pinned = g.r.lm.setup_dry_run(None).await.unwrap();
    assert_eq!((pinned["tag"].as_str(), pinned["pinned"].as_bool()), (Some("b13435"), Some(true)));
    assert!(pinned["digestNote"].is_null(), "no network was needed for the pinned build");
    assert!(g.hub.seen().is_empty(), "the pinned build is not read from GitHub");
    g.publish(TAG);
    let (other, _) = g.plan(TAG).await;
    assert_eq!((other["pinned"].as_bool(), other["digestNote"].as_str()), (Some(false), Some("digest from GitHub, not pinned by KAgent")));
    // The newest build: the first non-draft build tag of the list, never the pseudo release, and never pinned.
    g.hub.json("/repos/ggml-org/llama.cpp/releases", 200, json!([{"tag_name": "v1.2.0", "draft": false}, {"tag_name": "b20009", "draft": true}, {"tag_name": TAG, "draft": false}]));
    let v = g.r.lm.setup_dry_run(Some("newest")).await.unwrap();
    assert_eq!((v["tag"].as_str(), v["pinned"].as_bool()), (Some(TAG), Some(false)));
}

/// Condition 2: the request names the plan and nothing else.
#[tokio::test]
async fn the_request_carries_only_the_plan_id_and_the_tick_and_the_backend_is_chosen_again() {
    for body in [r#"{"planId":"x","backend":"vulkan"}"#, r#"{"planId":"x","tag":"b1"}"#, r#"{"planId":"x","url":"https://evil.example/a"}"#, r#"{"planId":"x","folder":"/etc"}"#, r#"{"planId":"x","sha256":"0"}"#, r#"{"tag":"b1"}"#, "{}"] {
        assert!(serde_json::from_str::<ApplyReq>(body).is_err(), "{body}");
    }
    assert!(serde_json::from_str::<ApplyReq>(r#"{"planId":"x"}"#).is_ok());
    assert!(serde_json::from_str::<ApplyReq>(r#"{"planId":"x","routerAtStart":true}"#).unwrap().router_at_start);

    let g = rg().await;
    g.publish(TAG);
    // An id nobody was shown is refused, and nothing was started.
    let e = g.apply(&"0".repeat(64), false).await.unwrap_err();
    assert!(format!("{e:?}").contains("not one KAgent showed"), "{e:?}");
    assert!(g.r.lm.llama_rows().is_empty() && !g.r.lm.llama_layout().lock_file().exists() && g.r.lm.setup.plan.lock().unwrap().is_none());
    // The machine changed after the plan was shown (a Vulkan-only machine now): the id differs, the apply is refused, nothing is fetched.
    let (_, id) = g.plan(TAG).await;
    *g.r.lm.setup.fixed.lock().unwrap() = Some(Fixed { facts: Facts { nvidia: None, nvidia_card: false, ..cuda_facts() }, ..Default::default() });
    g.hub.json(&format!("/repos/ggml-org/llama.cpp/releases/tags/{TAG}"), 200, json!({"tag_name": TAG, "draft": false, "assets": []}));
    let e = g.apply(&id, false).await.unwrap_err();
    assert!(format!("{e:?}").contains("changed") || format!("{e:?}").contains("no single file"), "{e:?}");
    assert!(g.r.lm.llama_rows().is_empty() && g.r.lm.setup.plan.lock().unwrap().is_none(), "no download, no recorded plan");
    assert!(!g.hub.seen().iter().any(|s| s.path.contains("/releases/download/")), "nothing was fetched");
}

/// Condition 1: only the apply makes a download of the group, the hook installs exactly that plan, once.
#[tokio::test]
async fn only_the_owners_apply_makes_a_download_and_the_hook_installs_exactly_that_plan_once() {
    let g = rg().await;
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, false).await.unwrap();
    assert_eq!(g.settled().await, Phase::Idle);
    let report = g.r.lm.setup.report.lock().unwrap().clone().unwrap();
    assert_eq!(report["loadTest"]["result"], "passed", "{report}");
    assert_eq!(g.fake.status("tiny").as_deref(), Some("unloaded"), "the model the test loaded is let go");
    let layout = g.r.lm.llama_layout();
    let rec = read_installed(&layout).unwrap().unwrap();
    assert_eq!((rec.active.tag.as_str(), rec.active.backend), (TAG, Backend::Cuda128));
    assert!(g.r.lm.setup.plan.lock().unwrap().is_none() && !layout.lock_file().exists(), "the plan is used once and the lock is released");
    // The downloads were the group's, from the setup host, at the built addresses (not the hostile one in the JSON).
    let seen = g.hub.seen();
    let dl: Vec<_> = seen.iter().filter(|s| s.path.contains("/releases/download/")).collect();
    assert!(!dl.is_empty() && dl.iter().all(|s| s.path.starts_with(&format!("/ggml-org/llama.cpp/releases/download/{TAG}/"))));
    // A finished row seen again (a replay) installs nothing: the plan is gone.
    let files = release::asset_name(TAG, Backend::Cuda128, release::Part::Main).unwrap();
    let row = super::tests_review::row(&layout, &files, &rec.active.sha256s[0], GROUP);
    let before = std::fs::read_to_string(layout.installed_file()).unwrap();
    g.r.lm.clone().after_llama_download(row).await;
    assert_eq!(std::fs::read_to_string(layout.installed_file()).unwrap(), before);
    assert!(matches!(*g.r.lm.setup.phase.lock().unwrap(), Phase::Idle));
    g.r.lm.shutdown().await;
}

#[tokio::test]
async fn a_second_apply_while_one_runs_is_refused_and_a_lock_nobody_holds_is_taken_over() {
    let g = rg().await;
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    let layout = g.r.lm.llama_layout();
    layout.ensure().unwrap();
    // A lock held by another live process (pid 1).
    std::fs::write(layout.lock_file(), serde_json::json!({"pid": 1, "start": crate::local_models::migrate::journal::start_time(1)}).to_string()).unwrap();
    let e = g.apply(&id, false).await.unwrap_err();
    assert!(format!("{e:?}").contains("another KAgent"), "{e:?}");
    assert!(g.r.lm.llama_rows().is_empty() && g.r.lm.setup.plan.lock().unwrap().is_none());
    // A lock of a process that is gone.
    std::fs::write(layout.lock_file(), serde_json::json!({"pid": 4_294_967_290u32, "start": 7}).to_string()).unwrap();
    g.hub.slow(true);
    g.apply(&id, false).await.unwrap();
    // The setup runs: a second apply is refused at once.
    let e = g.apply(&id, false).await.unwrap_err();
    assert!(format!("{e:?}").contains("already running"), "{e:?}");
    g.hub.slow(false);
    assert_eq!(g.settled().await, Phase::Idle);
    g.r.lm.shutdown().await;
}

#[tokio::test]
async fn the_router_is_set_to_start_with_the_daemon_only_when_the_owner_ticked() {
    let g = rg().await;
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, false).await.unwrap();
    g.settled().await;
    assert_eq!(g.ticks.load(Ordering::SeqCst), 0, "no tick, no setting");
    assert_eq!(g.r.lm.setup.report.lock().unwrap().clone().unwrap()["routerAtStart"], false);
    let g = rg().await;
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, true).await.unwrap();
    g.settled().await;
    assert_eq!(g.ticks.load(Ordering::SeqCst), 1);
    assert_eq!(g.r.lm.setup.report.lock().unwrap().clone().unwrap()["routerAtStart"], true);
    g.r.lm.shutdown().await;
}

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
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                if !name.starts_with("tests") && !name.ends_with("_tests.rs") && name != "fake_store.rs" {
                    out.push((p.strip_prefix(&root).unwrap().display().to_string(), std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
    }
    out
}

/// Condition 7 (and 1): the click is made in one file, the owner's routes are the only callers, no tool, agent route, MCP route or setting
/// names the routes or the core, and only the apply starts a download of the group.
#[test]
fn only_the_owners_routes_make_the_click_and_nothing_else_reaches_setup_update_rollback_or_remove() {
    let mut makers = Vec::new();
    let mut callers = Vec::new();
    for (rel, text) in sources() {
        let code = text.split("\n#[cfg(test)]\nmod ").next().unwrap_or("");
        if code.contains("SetupClick(())") {
            makers.push(rel.clone());
        }
        if code.contains(".setup_apply(") || code.contains(".setup_rollback(") || code.contains(".setup_remove(") {
            callers.push(rel.clone());
        }
        if rel.starts_with("tools/") || rel.starts_with("agent_api/") || rel.starts_with("mcp") || rel.contains("settings") || rel == "local_models/tool.rs" {
            for word in ["local-models/runtime", "setup_apply", "setup_rollback", "setup_remove", "setup_dry_run", "SetupClick"] {
                assert!(!text.contains(word), "{rel} reaches the llama.cpp setup ({word})");
            }
        }
    }
    assert_eq!(makers, ["local_models/runtime/http.rs"]);
    assert_eq!(callers, ["local_models/runtime/http.rs"]);
    // Only the apply starts a download of the group `llama`: the walk of `tests_callers.rs`.
    let server = include_str!("../../server.rs");
    let table = &server[server.find("let api_routes = Router::new()").unwrap()..server.find(".fallback(api_not_found);").unwrap()];
    for r in ["\"/local-models/runtime\"", "\"/local-models/runtime/setup\"", "\"/local-models/runtime/rollback\""] {
        assert!(table.contains(r), "{r} is in the owner's API table (the route walk probes each with no token, an agent token and a run token)");
    }
    let _: Option<SetupClick> = None;
}
