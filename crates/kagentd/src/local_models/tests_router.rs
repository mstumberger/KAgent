//! The llama.cpp router (local-models.md section 13) against a fake: the process is a shell script made with the project's helper that
//! answers `--help` with the recorded help of b13435 and `--list-devices` with an assumed list, logs its arguments and stays up (or
//! crashes, or ignores TERM); its HTTP is the loopback `FakeRouter`. No real llama-server, no network, no card is touched.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kagent_providers::router::LocalRouter;

use super::llama_args::tests::RECORDED_HELP;
use super::pull::Refusal;
use super::router::{Hook, RState};
use super::fake_router::FakeRouter;
use super::tests::{gpu, rig, Rig};

const TINY: &[u8] = include_bytes!("fixtures/tiny.gguf");

/// ASSUMED output of `--list-devices` (its format is not documented): see router_cards.rs.
const DEVICES: &str = "Available devices:\n  Vulkan0: NVIDIA GeForce RTX 3060 (12288 MiB, 12000 MiB free)\n";

const STAYS: &str = "trap 'exit 0' TERM\nwhile true; do sleep 0.1; done";
const IGNORES_TERM: &str = "trap '' TERM\nwhile true; do sleep 0.1; done";
const CRASHES: &str = "echo 'loading presets' >&2\necho 'boom: out of device memory' >&2\nexit 1";

/// The fake `llama-server`; the file its arguments are logged to.
fn fake_bin(dir: &Path, behaviour: &str) -> (PathBuf, PathBuf) {
    // Only the owner may change the folder of the binary (local-models.md section 13.1); a temporary folder follows the umask.
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let log = dir.join("args.log");
    let bin = dir.join("llama-server");
    let help = dir.join("help.txt");
    std::fs::write(&help, RECORDED_HELP).unwrap();
    let script = format!("#!/bin/bash\nif [ \"$1\" = \"--help\" ]; then cat '{}'; exit 0; fi\nif [ \"$1\" = \"--list-devices\" ]; then printf '%s' '{DEVICES}'; exit 0; fi\necho \"$@\" >> '{}'\n{behaviour}\n", help.display(), log.display());
    kagent_core::testkit::write_program(&bin, script);
    (bin, log)
}

fn put_model(r: &Rig, rel: &str) -> PathBuf {
    let p = r.lm.models_dir().join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, TINY).unwrap();
    p
}

/// A rig whose router binary is `behaviour` and whose router HTTP is a fake that knows `models`.
async fn router_rig(behaviour: &str, models: &[&str], load: Duration) -> (Rig, FakeRouter, PathBuf, tempfile::TempDir) {
    let bins = tempfile::tempdir().unwrap();
    let (bin, log) = fake_bin(bins.path(), behaviour);
    let fake = FakeRouter::start(models, load).await;
    let mut r = rig(gpu(12288, 12000), 64000).await;
    {
        let m = Arc::get_mut(&mut r.lm).unwrap();
        m.router_cfg.bin = Some(bin);
        m.router_cfg.search_path = false;
        m.router_cfg.ready_timeout = Duration::from_secs(5);
        m.router_cfg.stop_wait = Duration::from_millis(400);
        m.router_cfg.backoff = [Duration::from_millis(20); 3];
        m.router_cfg.http_base = Some(fake.base.clone());
        // The HTTP is a fake in this test process, not the child's socket: the proof of the port is a stand-in here, and
        // `the_key_is_not_used_when_another_program_holds_the_port` shows the refusal. `router_trust` tests the real proof.
        m.router_cfg.prove_port = |_, _| true;
    }
    (r, fake, log, bins)
}

async fn wait_for(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..600 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

fn pid_of(r: &Rig) -> Option<u32> {
    r.lm.router.st.lock().unwrap().proc.as_ref().map(|p| p.pid)
}

fn state_of(r: &Rig) -> RState {
    r.lm.router.st.lock().unwrap().state
}

#[tokio::test]
async fn the_router_starts_on_loopback_with_the_key_in_a_private_file_and_makes_its_provider() {
    let (r, fake, log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    let access = r.lm.ensure_router().await.unwrap();
    assert_eq!(access.base_url, format!("{}/v1", fake.base));
    let args = std::fs::read_to_string(&log).unwrap();
    let data = &r.lm.dirs.data;
    assert!(args.contains(&format!("--models-preset {}", data.join("models/presets.ini").display())), "{args}");
    assert!(args.contains("--host 127.0.0.1 --port ") && args.contains(&format!("--api-key-file {}", data.join("models/router.key").display())), "{args}");
    assert!(args.contains("--models-memory-margin 500") && args.contains(&format!("--sleep-idle-seconds {}", super::LocalModels::idle_limit(Duration::from_secs(600)).as_secs())) && args.contains(&format!("--cache-disk {}", data.join("prompt-cache").display())), "{args}");
    assert!(!args.contains(&access.key) && !args.contains("--api-key ") && !args.contains("0.0.0.0"), "never the key, never every address: {args}");
    for f in ["models/router.key", "models/presets.ini"] {
        assert_eq!(std::fs::metadata(data.join(f)).unwrap().permissions().mode() & 0o777, 0o600, "{f} is private");
    }
    assert_eq!(std::fs::read_to_string(data.join("models/router.key")).unwrap().trim(), access.key);
    let presets = std::fs::read_to_string(data.join("models/presets.ini")).unwrap();
    assert!(presets.starts_with("version = 1\n") && presets.contains("[tiny]") && presets.contains("device = Vulkan0"), "{presets}");
    assert!(data.join("prompt-cache").is_dir() && data.join("models/router.json").exists());
    // The provider: id local, the router's address, no key stored anywhere in providers.json.
    let p = r.providers.kagent_router().unwrap();
    assert_eq!((p.id.as_str(), p.name.as_str(), p.api.base_url.as_str(), p.api_key.as_str()), ("local", "Local (llama.cpp)", "http://127.0.0.1:0/v1", ""), "no live port and no key are saved");
    let file_now = std::fs::read_to_string(r._dir.path().join("providers.json")).unwrap();
    assert!(!file_now.contains(&access.base_url), "the live address is not in providers.json");
    assert_eq!(p.models.iter().map(|m| (m.id.as_str(), m.enabled)).collect::<Vec<_>>(), vec![("tiny", true)]);
    let file = std::fs::read_to_string(r._dir.path().join("providers.json")).unwrap();
    assert!(!file.contains(&access.key), "the key is not in providers.json");
    // A second request reuses the running router.
    let pid = pid_of(&r).unwrap();
    r.lm.ensure_router().await.unwrap();
    assert_eq!(pid_of(&r), Some(pid));
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1, "started once");
    r.lm.shutdown().await;
    assert!(!kagent_core::tools::exec::group_alive(pid) && !data.join("models/router.json").exists());
    assert!(r.lm.ensure_router().await.is_err(), "nothing starts after the daemon's shutdown");
}

#[tokio::test]
async fn a_change_of_the_presets_restarts_the_router_only_when_no_request_is_in_flight() {
    let (r, _fake, log, _bins) = router_rig(STAYS, &["tiny", "other"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    r.lm.ensure_router().await.unwrap();
    let first = pid_of(&r).unwrap();
    let hook = Hook(Arc::downgrade(&r.lm));
    let flight = hook.begin();
    put_model(&r, "y/other.gguf");
    r.lm.presets_changed();
    wait_for("the pending restart", || r.lm.router.st.lock().unwrap().in_flight == 1 && std::fs::read_to_string(&log).unwrap().lines().count() == 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(pid_of(&r), Some(first), "a request in flight is never cut");
    drop(flight);
    wait_for("the restart", || pid_of(&r).is_some_and(|p| p != first) && state_of(&r) == RState::Running).await;
    assert!(!kagent_core::tools::exec::group_alive(first));
    let p = r.providers.kagent_router().unwrap();
    assert_eq!(p.models.iter().filter(|m| m.enabled).count(), 2);
    // The same presets again: no restart.
    let second = pid_of(&r).unwrap();
    r.lm.presets_changed();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(pid_of(&r), Some(second));
    // A file that goes: its row is switched off, not deleted.
    std::fs::remove_file(r.lm.models_dir().join("y/other.gguf")).unwrap();
    r.lm.presets_changed();
    wait_for("the restart without it", || pid_of(&r).is_some_and(|p| p != second) && state_of(&r) == RState::Running).await;
    let rows: Vec<(String, bool)> = r.providers.kagent_router().unwrap().models.iter().map(|m| (m.id.clone(), m.enabled)).collect();
    assert!(rows.contains(&("other".into(), false)) && rows.contains(&("tiny".into(), true)), "{rows:?}");
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_router_that_keeps_crashing_is_restarted_three_times_then_marked_failed_with_its_last_line() {
    let (r, _fake, log, _bins) = router_rig(CRASHES, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    let _ = r.lm.ensure_router().await;
    wait_for("the fourth start and the failure", || {
        let st = r.lm.router.st.lock().unwrap();
        st.state == RState::Failed && st.error.as_deref().is_some_and(|e| e.contains("ended 4 times"))
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 4, "the first start and three restarts, no more");
    let err = r.lm.router.st.lock().unwrap().error.clone().unwrap();
    assert_eq!(err, "llama-server ended 4 times in 10 minutes: boom: out of device memory");
    let v = r.lm.router_view().await;
    assert_eq!((v["state"].as_str(), v["error"].as_str()), (Some("failed"), Some(err.as_str())));
    assert!(!r.lm.dirs.data.join("models/router.json").exists());
}

#[tokio::test]
async fn a_router_that_ignores_term_is_killed_after_the_wait() {
    let (r, _fake, _log, _bins) = router_rig(IGNORES_TERM, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    r.lm.ensure_router().await.unwrap();
    let pid = pid_of(&r).unwrap();
    let start = std::time::Instant::now();
    r.lm.stop_router().await;
    assert!(start.elapsed() >= Duration::from_millis(400), "TERM got its wait: {:?}", start.elapsed());
    wait_for("the KILL", || !kagent_core::tools::exec::group_alive(pid)).await;
    assert_eq!(state_of(&r), RState::Stopped);
    assert!(pid_of(&r).is_none(), "a stop is not a crash: nothing restarts");
}

#[tokio::test]
async fn load_and_unload_go_to_the_router_and_the_page_sees_loading_then_loaded() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::from_millis(500)).await;
    let path = put_model(&r, "x/tiny.gguf");
    let before = r.lm.router_view().await;
    assert_eq!((before["state"].as_str(), before["models"][0]["status"].as_str()), (Some("stopped"), Some("unloaded")), "reading never starts the router");
    assert!(pid_of(&r).is_none());
    assert!(matches!(r.lm.router_load("nope").await, Err(Refusal::Missing(_))));
    assert!(matches!(r.lm.router_unload("tiny").await, Err(Refusal::Conflict(m)) if m.contains("not running")));
    r.lm.router_load("tiny").await.unwrap();
    let v = r.lm.router_view().await;
    assert_eq!((v["state"].as_str(), v["models"][0]["status"].as_str()), (Some("running"), Some("loading")));
    let lib = r.lm.library_view(false).await;
    let row = lib["files"].as_array().unwrap().iter().find(|f| f["path"] == path.to_str().unwrap()).unwrap().clone();
    assert_eq!((row["router"]["id"].as_str(), row["router"]["status"].as_str()), (Some("tiny"), Some("loading")));
    wait_for("loaded", || fake.status("tiny").as_deref() == Some("loaded")).await;
    assert_eq!(r.lm.router_view().await["models"][0]["status"], "loaded");
    r.lm.router_unload("tiny").await.unwrap();
    assert_eq!(fake.status("tiny").as_deref(), Some("unloaded"));
    assert!(matches!(r.lm.router_unload("tiny").await, Err(Refusal::Conflict(m)) if m == "model is not running"));
    let key = r.lm.router_access().unwrap().key;
    let seen = fake.seen();
    assert!(seen.iter().any(|(w, _)| w == "POST /models/unload wait=1"), "{seen:?}");
    assert!(seen.iter().all(|(_, k)| *k == key), "every request carries the key: {seen:?}");
    assert!(!seen.iter().any(|(w, _)| w.contains("slots")), "never /slots");
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_conversation_request_starts_the_router_and_waits_for_the_model() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::from_millis(300)).await;
    put_model(&r, "x/tiny.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    // The provider exists from an earlier run; the router does not run yet.
    r.providers.put_kagent_router(&[kagent_providers::store::RouterModel { id: "tiny".into(), roles: vec!["chat".into()], context: 8192 }]).unwrap();
    let client = kagent_providers::ProvidersClient::new(r.providers.clone());
    let req = kagent_core::model::ModelRequest { model_ref: "local::tiny".into(), system: String::new(), messages: vec![kagent_core::protocol::Message::user("hi")], tools: vec![], options: Default::default(), layout: Default::default() };
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let answer = kagent_core::model::ModelClient::complete(&client, req, tx, tokio_util::sync::CancellationToken::new()).await.unwrap();
    assert_eq!(answer.text, "hello");
    assert_eq!(state_of(&r), RState::Running);
    assert_eq!(fake.status("tiny").as_deref(), Some("loaded"));
    assert_eq!(r.lm.router.st.lock().unwrap().in_flight, 0);
    r.lm.shutdown().await;
}

#[tokio::test]
async fn without_llama_server_the_page_says_what_to_install_and_nothing_starts() {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    Arc::get_mut(&mut r.lm).unwrap().router_cfg.search_path = false;
    put_model(&r, "x/tiny.gguf");
    let err = r.lm.ensure_router().await.unwrap_err();
    assert!(err.contains("not installed") && err.contains("KAgent installs nothing"), "{err}");
    assert_eq!(r.lm.router_view().await["state"], "notInstalled");
    assert!(matches!(r.lm.router_load("tiny").await, Err(Refusal::Conflict(_))));
    let info = r.lm.llama_info().await;
    assert_eq!((info["installed"].as_bool(), info["router"]["models"][0]["id"].as_str()), (Some(false), Some("tiny")));
    assert!(r.providers.kagent_router().is_none(), "no provider without a router");
}

#[tokio::test]
async fn a_router_the_last_daemon_left_is_stopped_and_another_program_is_not() {
    let r = rig(gpu(12288, 12000), 64000).await;
    let bins = tempfile::tempdir().unwrap();
    let (bin, _) = fake_bin(bins.path(), STAYS);
    let models = r.lm.dirs.data.join("models");
    std::fs::create_dir_all(&models).unwrap();
    use std::os::unix::process::CommandExt;
    let _ = bin;
    // A process whose argv[0] is a llama-server, with the arguments `presets` (bash renamed by `exec -a`; `; :` keeps bash running).
    let spawn = |presets: &Path| {
        std::process::Command::new("bash").arg("-c").arg("exec -a /opt/llama/llama-server bash -c 'sleep 30; :' x --models-preset \"$0\" --port 1").arg(presets).process_group(0).spawn().unwrap()
    };
    let wait_cmdline = |pid: u32| {
        for _ in 0..200 {
            if std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default().starts_with(b"/opt/llama/llama-server") {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the stand-in never renamed itself");
    };
    let record = |pid: u32| std::fs::write(models.join("router.json"), serde_json::json!({"pid": pid, "port": 1}).to_string()).unwrap();
    // The owner's own llama-server with another presets file: left alone.
    let mut own = spawn(&r.lm.dirs.data.join("elsewhere/presets.ini"));
    wait_cmdline(own.id());
    record(own.id());
    r.lm.stop_leftover_router().await;
    assert!(kagent_core::tools::exec::group_alive(own.id()), "another presets file: not KAgent's router, not touched");
    assert!(!models.join("router.json").exists(), "the record is removed either way");
    own.kill().unwrap();
    own.wait().unwrap();
    // A program that is no llama-server at all (a reused pid), named in M3's servers.json too: left alone.
    let mut other = std::process::Command::new("sleep").arg("30").process_group(0).spawn().unwrap();
    record(other.id());
    std::fs::write(models.join("servers.json"), serde_json::json!({"pid": other.id(), "port": 1}).to_string()).unwrap();
    r.lm.stop_leftover_router().await;
    assert!(kagent_core::tools::exec::group_alive(other.id()), "not a llama-server: not touched");
    assert!(!models.join("servers.json").exists() && !models.join("router.json").exists());
    other.kill().unwrap();
    other.wait().unwrap();
    // KAgent's router (its presets file in this data folder): stopped.
    let mut ours = spawn(&r.lm.presets_file());
    wait_cmdline(ours.id());
    record(ours.id());
    r.lm.stop_leftover_router().await;
    let status = tokio::task::spawn_blocking(move || ours.wait()).await.unwrap().unwrap();
    assert!(!status.success(), "it was stopped");
    assert!(!models.join("router.json").exists());
}

#[tokio::test]
async fn the_key_is_not_used_when_another_program_holds_the_port() {
    let (mut r, fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    Arc::get_mut(&mut r.lm).unwrap().router_cfg.prove_port = |_, _| false;
    put_model(&r, "x/tiny.gguf");
    let e = r.lm.ensure_router().await.unwrap_err();
    assert!(e.contains("another program answers on port"), "{e}");
    assert_eq!(state_of(&r), RState::Failed);
    assert!(r.lm.router_access().is_none(), "no access is handed out");
    wait_for("the child stopped", || pid_of(&r).is_none()).await;
    let key = std::fs::read_to_string(r.lm.key_file()).unwrap().trim().to_string();
    assert!(fake.seen().iter().all(|(_, k)| *k != key), "nothing carried the key: {:?}", fake.seen());
    assert!(r.providers.kagent_router().is_none(), "no provider for a router that was not proven");
}

#[tokio::test]
async fn every_start_gets_a_new_key() {
    let (r, _fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    let first = r.lm.ensure_router().await.unwrap().key;
    r.lm.restart_router().await;
    let second = r.lm.ensure_router().await.unwrap().key;
    assert!(first != second && second.len() == 64, "rotated");
    assert_eq!(std::fs::read_to_string(r.lm.key_file()).unwrap().trim(), second);
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_binary_others_can_change_is_refused_with_its_path_and_nothing_starts() {
    let (r, fake, log, bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(bins.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
    let e = r.lm.ensure_router().await.unwrap_err();
    assert!(e.contains("is not used") && e.contains("can be written by others"), "{e}");
    let info = r.lm.llama_info().await;
    assert_eq!(info["installed"], false);
    assert_eq!(info["path"], bins.path().join("llama-server").display().to_string());
    assert!(info["hint"].as_str().unwrap().contains("can be written by others"));
    assert_eq!(info["router"]["state"], "failed");
    assert!(!log.exists(), "the binary never ran");
    assert!(fake.seen().is_empty());
    std::fs::set_permissions(bins.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
}

/// GATED: the real router (KAGENT_IT=1 and `llama-server` on PATH): it starts with KAgent's command line, answers `/health` and lists
/// the presets, and stops on TERM. It loads no model. Not run on this machine (no llama-server on PATH): listed as not verified.
#[tokio::test]
async fn gated_the_real_router_starts_lists_its_presets_and_stops() {
    if std::env::var("KAGENT_IT").as_deref() != Ok("1") || kagent_core::tools::xdg::which("llama-server").is_none() {
        return;
    }
    let mut r = rig(gpu(12288, 12000), 64000).await;
    Arc::get_mut(&mut r.lm).unwrap().router_cfg.ready_timeout = Duration::from_secs(60);
    put_model(&r, "x/tiny.gguf");
    r.lm.ensure_router().await.unwrap();
    let v = r.lm.router_view().await;
    assert_eq!(v["state"], "running", "{v}");
    assert!(v["models"].as_array().unwrap().iter().any(|m| m["id"] == "tiny"), "{v}");
    let pid = pid_of(&r).unwrap();
    r.lm.shutdown().await;
    assert!(!kagent_core::tools::exec::group_alive(pid));
}

#[tokio::test]
async fn the_daemons_callers_reach_the_live_router_and_never_the_saved_address() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.providers.put_kagent_router(&[kagent_providers::store::RouterModel { id: "tiny".into(), roles: vec!["chat".into(), "embedding".into(), "vision".into()], context: 8192 }]).unwrap();
    // The provider's Refresh starts the router and lists its models at the live address with the key.
    let p = crate::api::providers::refresh_models(&r.providers, "local").await.ok().expect("the list is read");
    assert!(p.models.iter().any(|m| m.id == "tiny"));
    let key = r.lm.router_access().unwrap().key;
    // Embeddings (memory text) go to the live router.
    let e = crate::memory::ProviderEmbedder::new(r.providers.clone());
    let v = crate::memory::Embedder::embed(&e, "local::tiny", &["memory text".into()]).await.unwrap();
    assert_eq!(v, vec![vec![0.5, 0.25]]);
    // Screen watch's local vision: the model names the router, never an address; the look reaches it.
    r.settings.write().unwrap().extra.insert("visionModel".into(), serde_json::json!("local::tiny"));
    let m = crate::screen_watch::vision::local_model(&r.providers, &r.settings, &r.lm).await.unwrap();
    assert_eq!(m.base, "http://127.0.0.1:0/v1", "nothing live is kept with the watch");
    assert!(crate::screen_watch::vision::ask_local(&m, b"jpeg", "a goal").await.is_err(), "unreached: refused");
    let said = crate::screen_watch::vision::look_router(&r.providers, "local::tiny", b"jpeg", "a goal").await.unwrap();
    assert_eq!(said, "hello");
    let seen = fake.seen();
    for what in ["GET /v1/models", "POST /v1/embeddings", "POST /v1/chat/completions"] {
        assert!(seen.iter().any(|(w, k)| w == what && *k == key), "{what} with the key: {seen:?}");
    }
    assert_eq!(r.providers.kagent_router().unwrap().api.base_url, "http://127.0.0.1:0/v1");
    assert_eq!(r.lm.router.st.lock().unwrap().in_flight, 0);
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_restart_that_waited_for_a_start_does_not_cut_a_request_that_began_meanwhile() {
    let (r, _fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    r.lm.ensure_router().await.unwrap();
    let first = pid_of(&r).unwrap();
    // A restart was decided (no request then); a request begins before it gets the start lock.
    let hook = Hook(Arc::downgrade(&r.lm));
    let flight = hook.begin();
    r.lm.restart_router().await;
    assert_eq!(pid_of(&r), Some(first), "the request in flight is not cut");
    assert!(r.lm.router.st.lock().unwrap().pending_restart, "the restart waits for it");
    drop(flight);
    wait_for("the restart after the request", || pid_of(&r).is_some_and(|p| p != first) && state_of(&r) == RState::Running).await;
    // The daemon's own requests count too: a Load holds a flight while it runs.
    let second = pid_of(&r).unwrap();
    let own = r.lm.router_flight();
    assert_eq!(r.lm.router.st.lock().unwrap().in_flight, 1);
    r.lm.restart_router().await;
    assert_eq!(pid_of(&r), Some(second));
    drop(own);
    wait_for("the restart after the daemon's request", || pid_of(&r).is_some_and(|p| p != second) && state_of(&r) == RState::Running).await;
    r.lm.router_load("tiny").await.unwrap();
    assert_eq!(r.lm.router.st.lock().unwrap().in_flight, 0, "the Load's flight ended with it");
    r.lm.shutdown().await;
}

#[tokio::test]
async fn preset_ids_are_kept_per_file_and_a_gone_files_id_is_not_given_to_another() {
    let (r, _fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    let a = put_model(&r, "one/qwen.gguf");
    let b = put_model(&r, "two/qwen.gguf");
    let ids = r.lm.library_ids(&r.lm.found());
    let id_of = |ids: &[(String, PathBuf)], p: &Path| ids.iter().find(|(_, q)| q == p).map(|(i, _)| i.clone()).unwrap();
    let (ia, ib) = (id_of(&ids, &a), id_of(&ids, &b));
    assert!(ia != ib && [&ia, &ib].iter().any(|i| *i == "qwen"), "{ids:?}");
    let hashed = if ia == "qwen" { &ib } else { &ia };
    assert!(hashed.starts_with("qwen-") && hashed.len() == "qwen-".len() + 6, "a short hash of the path, not a number: {hashed}");
    let file = r.lm.dirs.data.join("models/preset-ids.json");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    // The file that has the plain id goes: the other keeps its id, and the plain id is not in the library.
    let (gone, kept, kept_id) = if ia == "qwen" { (&a, &b, ib.clone()) } else { (&b, &a, ia.clone()) };
    std::fs::remove_file(gone).unwrap();
    let ids = r.lm.library_ids(&r.lm.found());
    assert_eq!(ids, vec![(kept_id, kept.clone())]);
    let e = r.lm.router_load("qwen").await.unwrap_err();
    assert!(matches!(&e, Refusal::Missing(m) if m.contains("not a model of the library")), "{e:?}");
}
