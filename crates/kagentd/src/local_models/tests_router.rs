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

pub(super) const STAYS: &str = "trap 'exit 0' TERM\nwhile true; do sleep 0.1; done";
const IGNORES_TERM: &str = "trap '' TERM\nwhile true; do sleep 0.1; done";
/// Says its key on stderr (the file `--api-key-file` names) and ends.
pub(super) const SAYS_KEY: &str = "k=''; while [ $# -gt 0 ]; do if [ \"$1\" = --api-key-file ]; then k=\"$2\"; fi; shift; done\necho \"starting with api key $(cat \"$k\")\" >&2\nexit 1";
const CRASHES: &str = "echo 'loading presets' >&2\necho 'boom: out of device memory' >&2\nexit 1";

/// The fake `llama-server`; the file its arguments are logged to.
pub(super) fn fake_bin(dir: &Path, behaviour: &str) -> (PathBuf, PathBuf) {
    // Only the owner may change the folder of the binary (local-models.md section 13.1); a temporary folder follows the umask.
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap(); // not a program
    let log = dir.join("args.log");
    let bin = dir.join("llama-server");
    let help = dir.join("help.txt");
    std::fs::write(&help, RECORDED_HELP).unwrap();
    let script = format!("#!/bin/bash\nif [ \"$1\" = \"--help\" ]; then cat '{}'; exit 0; fi\nif [ \"$1\" = \"--list-devices\" ]; then printf '%s' '{DEVICES}'; exit 0; fi\necho \"$@\" >> '{}'\n{behaviour}\n", help.display(), log.display());
    kagent_core::testkit::write_program(&bin, script);
    (bin, log)
}

pub(super) fn put_model(r: &Rig, rel: &str) -> PathBuf {
    let p = r.lm.models_dir().join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, TINY).unwrap();
    p
}

/// A rig whose router binary is `behaviour` and whose router HTTP is a fake that knows `models`.
pub(super) async fn router_rig(behaviour: &str, models: &[&str], load: Duration) -> (Rig, FakeRouter, PathBuf, tempfile::TempDir) {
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
        m.router_cfg.trust_root = Some(bins.path().to_path_buf());
    }
    (r, fake, log, bins)
}

pub(super) async fn wait_for(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..600 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

/// The lines the fake `llama-server` has logged so far (none while it has not run its launch line). The router counts as ready when
/// its HTTP answers, and in these tests that HTTP is the fake in this process: the child's own first line can come after `ensure_router`.
pub(super) fn logged(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log).map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default()
}

/// Waits until the fake process has logged `n` launch lines, then returns them joined.
pub(super) async fn wait_logged(log: &Path, n: usize) -> String {
    wait_for("the fake llama-server to log its arguments", || logged(log).len() >= n).await;
    logged(log).join("\n")
}

pub(super) fn pid_of(r: &Rig) -> Option<u32> {
    r.lm.router.st.lock().unwrap().proc.as_ref().map(|p| p.pid)
}

pub(super) fn state_of(r: &Rig) -> RState {
    r.lm.router.st.lock().unwrap().state
}

#[tokio::test]
async fn the_router_starts_on_loopback_with_the_key_in_a_private_file_and_makes_its_provider() {
    let (r, fake, log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    let access = r.lm.ensure_router().await.unwrap();
    assert_eq!(access.base_url, format!("{}/v1", fake.base));
    let args = wait_logged(&log, 1).await;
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
    let flight = hook.begin().await.unwrap();
    put_model(&r, "y/other.gguf");
    r.lm.presets_changed();
    wait_for("the pending restart", || r.lm.router.st.lock().unwrap().in_flight == 1 && logged(&log).len() == 1).await;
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
    // A file that goes, deleted by any program: noticed at the next look, its row is switched off, not deleted.
    r.lm.notice_gone_files();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(pid_of(&r), Some(second), "nothing is gone: no restart");
    std::fs::remove_file(r.lm.models_dir().join("y/other.gguf")).unwrap();
    r.lm.notice_gone_files();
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
    // The rig's HTTP is ready before the fake has run its first line: a TERM that comes before its `trap` ends it at once (seen
    // under load, 2026-12-29). Bit 14 of SigIgn is SIGTERM.
    wait_for("the fake ignores TERM", || {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let mask = status.lines().find_map(|l| l.strip_prefix("SigIgn:")).and_then(|h| u64::from_str_radix(h.trim(), 16).ok());
        mask.is_some_and(|m| m & (1 << 14) != 0)
    })
    .await;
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
async fn the_owner_starts_frees_restarts_and_stops_the_router() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::from_millis(50)).await;
    put_model(&r, "x/tiny.gguf");
    assert!(matches!(r.lm.router_stop(false).await, Err(Refusal::Conflict(m)) if m.contains("not running")));
    assert!(matches!(r.lm.router_free().await, Err(Refusal::Conflict(_))));
    r.lm.router_start().await.unwrap();
    let first = pid_of(&r).unwrap();
    r.lm.router_load("tiny").await.unwrap();
    wait_for("loaded", || fake.status("tiny").as_deref() == Some("loaded")).await;
    {
        // A request in flight: neither its model nor the router is taken from it, unless the owner says so.
        let _flight = r.lm.router_flight().await.unwrap();
        assert!(matches!(r.lm.router_free().await, Err(Refusal::Conflict(_))));
        assert!(matches!(r.lm.router_stop(false).await, Err(Refusal::Conflict(m)) if m.contains("running")));
        assert_eq!(fake.status("tiny").as_deref(), Some("loaded"));
    }
    assert_eq!(r.lm.router_free().await.unwrap()["unloaded"], serde_json::json!(["tiny"]));
    assert_eq!((fake.status("tiny").as_deref(), pid_of(&r)), (Some("unloaded"), Some(first)), "the router stays");
    assert_eq!(r.lm.router_restart().await.unwrap()["waiting"], false);
    let second = pid_of(&r).unwrap();
    assert_ne!(first, second);
    let _flight = r.lm.router_flight().await.unwrap();
    r.lm.router_stop(true).await.unwrap();
    assert_eq!((state_of(&r), pid_of(&r)), (RState::Stopped, None));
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
    let renamed = |pid: u32| std::fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default().starts_with(b"/opt/llama/llama-server");
    let record = |pid: u32| std::fs::write(models.join("router.json"), serde_json::json!({"pid": pid, "port": 1}).to_string()).unwrap();
    // The owner's own llama-server with another presets file: left alone.
    let mut own = spawn(&r.lm.dirs.data.join("elsewhere/presets.ini"));
    wait_for("the stand-in renamed itself", || renamed(own.id())).await;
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
    wait_for("the stand-in renamed itself", || renamed(ours.id())).await;
    record(ours.id());
    r.lm.stop_leftover_router().await;
    let status = tokio::task::spawn_blocking(move || ours.wait()).await.unwrap().unwrap();
    assert!(!status.success(), "it was stopped");
    assert!(!models.join("router.json").exists());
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
