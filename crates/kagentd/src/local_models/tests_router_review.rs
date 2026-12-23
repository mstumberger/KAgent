//! The router's guards after the review (local-models.md sections 13.1 to 13.5): the key only for the child that holds the port, a new
//! key per start, a binary only the owner can change, every daemon caller reaching the live address, a restart that waits for a request
//! that began meanwhile, stable preset ids and the key never in a stderr line shown. Same fakes as `tests_router.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kagent_providers::router::LocalRouter;

use super::pull::Refusal;
use super::router::{Hook, RState};
use super::tests_router::{logged, pid_of, put_model, router_rig, state_of, wait_for, wait_logged, SAYS_KEY, STAYS};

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
    std::fs::set_permissions(bins.path(), std::fs::Permissions::from_mode(0o777)).unwrap(); // not a program
    let e = r.lm.ensure_router().await.unwrap_err();
    assert!(e.contains("is not used") && e.contains("by other users") && e.contains("run: chmod "), "{e}");
    let info = r.lm.llama_info().await;
    assert_eq!(info["installed"], false);
    assert_eq!(info["path"], bins.path().join("llama-server").display().to_string());
    assert!(info["hint"].as_str().unwrap().contains("by other users"));
    assert_eq!(info["router"]["state"], "failed");
    assert!(!log.exists(), "the binary never ran");
    assert!(fake.seen().is_empty());
    std::fs::set_permissions(bins.path(), std::fs::Permissions::from_mode(0o700)).unwrap(); // not a program
}

#[tokio::test]
async fn the_daemons_callers_reach_the_live_router_and_never_the_saved_address() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    // Its projector: the row reads images (the look is refused without it).
    put_model(&r, "x/mmproj-F16.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.providers.put_kagent_router(&[kagent_providers::store::RouterModel { id: "tiny".into(), roles: vec!["chat".into(), "embedding".into(), "vision".into()], context: 8192 }]).unwrap();
    // The provider's Refresh starts the router and lists its models at the live address with the key.
    let p = crate::api::providers::refresh_models(&r.providers, "local").await.expect("the list is read");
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
    let said = crate::screen_watch::vision::look_router(&r.providers, "local::tiny", b"jpeg", "a goal", &tokio_util::sync::CancellationToken::new()).await.unwrap();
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
    let flight = hook.begin().await.unwrap();
    r.lm.restart_router().await;
    assert_eq!(pid_of(&r), Some(first), "the request in flight is not cut");
    assert!(r.lm.router.st.lock().unwrap().pending_restart, "the restart waits for it");
    drop(flight);
    wait_for("the restart after the request", || pid_of(&r).is_some_and(|p| p != first) && state_of(&r) == RState::Running).await;
    // The daemon's own requests count too: a Load holds a flight while it runs.
    let second = pid_of(&r).unwrap();
    let own = r.lm.router_flight().await.unwrap();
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

#[tokio::test]
async fn the_last_line_of_stderr_never_shows_the_key_on_the_page_or_in_an_error() {
    let (r, _fake, _log, _bins) = router_rig(SAYS_KEY, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    // The fake's /health answers at once, so the start succeeds and the process ends right after: a crash with that line.
    let _ = r.lm.ensure_router().await;
    let hexrun = |s: &str| s.split(|c: char| !c.is_ascii_hexdigit()).any(|w| w.len() >= 32);
    wait_for("the first crash", || r.lm.router.st.lock().unwrap().error.is_some()).await;
    let first = r.lm.router.st.lock().unwrap().error.clone().unwrap();
    assert!(first.contains("starting with api key") && !hexrun(&first), "{first}");
    wait_for("the crash limit", || r.lm.router.st.lock().unwrap().error.as_deref().is_some_and(|e| e.contains("ended 4 times"))).await;
    let key = std::fs::read_to_string(r.lm.key_file()).unwrap().trim().to_string();
    let view = r.lm.router_view().await.to_string();
    assert!(view.contains("starting with api key") && !view.contains(&key) && !hexrun(&view), "{view}");
    r.lm.shutdown().await;
}

/// A router whose restart waits for `flight`; `bound` and `gate` are the waits of section 13.4.
async fn rig_with(bound: Duration, gate: Duration) -> (super::tests::Rig, super::fake_router::FakeRouter, PathBuf, tempfile::TempDir) {
    let (mut r, fake, log, bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    {
        let m = Arc::get_mut(&mut r.lm).unwrap();
        m.router_cfg.restart_bound = bound;
        m.router_cfg.gate_wait = gate;
    }
    put_model(&r, "x/tiny.gguf");
    r.lm.ensure_router().await.unwrap();
    (r, fake, log, bins)
}

fn pending(r: &super::tests::Rig) -> bool {
    r.lm.router.st.lock().unwrap().pending_restart
}

#[tokio::test]
async fn a_crash_restart_and_a_stop_end_a_waiting_restart() {
    let (r, _fake, _log, _bins) = rig_with(Duration::from_secs(600), Duration::from_secs(5)).await;
    let first = pid_of(&r).unwrap();
    let flight = r.lm.router_flight().await.unwrap();
    r.lm.restart_router().await;
    assert!(pending(&r));
    // The router crashes: it comes back with the current presets, and the waiting restart is done with that.
    std::process::Command::new("kill").args(["-KILL", &first.to_string()]).status().unwrap();
    wait_for("the crash restart", || pid_of(&r).is_some_and(|p| p != first) && state_of(&r) == RState::Running).await;
    assert!(!pending(&r), "the crash restart ended it");
    let second = pid_of(&r).unwrap();
    drop(flight);
    r.lm.restart_if_due().await;
    assert_eq!(pid_of(&r), Some(second), "no second restart, no models loaded again for nothing");
    // A stop ends it too, and a stopped router is not started again by the end of a request.
    let flight = r.lm.router_flight().await.unwrap();
    r.lm.restart_router().await;
    assert!(pending(&r));
    r.lm.stop_router().await;
    assert!(!pending(&r), "the stop ended it");
    drop(flight);
    r.lm.restart_if_due().await;
    assert_eq!((state_of(&r), pid_of(&r)), (RState::Stopped, None), "a stopped router stays stopped");
    r.lm.shutdown().await;
}

#[tokio::test]
async fn under_steady_load_a_waiting_restart_holds_new_requests_at_its_bound_and_then_happens() {
    let (r, _fake, _log, _bins) = rig_with(Duration::from_millis(50), Duration::from_secs(10)).await;
    let first = pid_of(&r).unwrap();
    let old = r.lm.router_flight().await.unwrap();
    r.lm.restart_router().await;
    // Before the bound a new request goes in at once.
    let early = r.lm.router_flight().await.unwrap();
    drop(early);
    wait_for("the bound", || r.lm.router.st.lock().unwrap().pending_since.is_some_and(|t| t.elapsed() >= Duration::from_millis(50))).await;
    assert!(tokio::time::timeout(Duration::from_millis(300), r.lm.router_flight()).await.is_err(), "past the bound a new request waits");
    let lm = r.lm.clone();
    let waiting = tokio::spawn(async move { lm.router_flight().await.map(|_| ()) });
    assert_eq!(pid_of(&r), Some(first), "the request in flight is not cut");
    drop(old);
    waiting.await.unwrap().unwrap();
    wait_for("the restart", || pid_of(&r).is_some_and(|p| p != first) && state_of(&r) == RState::Running).await;
    assert!(!pending(&r));
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_request_at_the_gate_ends_with_an_error_when_the_restart_takes_too_long() {
    let (r, _fake, _log, _bins) = rig_with(Duration::ZERO, Duration::from_millis(200)).await;
    let held = r.lm.router_flight().await.unwrap();
    r.lm.restart_router().await;
    let e = r.lm.router_flight().await.err().expect("refused at the gate");
    assert!(e.contains("did not finish within"), "{e}");
    drop(held);
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_damaged_id_list_is_kept_aside_told_once_and_rebuilt_from_the_paths() {
    let (r, _fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    let a = put_model(&r, "one/qwen.gguf");
    let g = put_model(&r, "gemma.gguf");
    let file = r.lm.dirs.data.join("models/preset-ids.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"{\"qwen\": \"/somewhere/qwen.gguf\", trunc").unwrap();
    let mut events = r.lm.events.subscribe();
    let ids = r.lm.library_ids(&r.lm.found());
    assert!(ids.contains(&("qwen".to_string(), a.clone())) && ids.contains(&("gemma".to_string(), g.clone())), "{ids:?}");
    assert_eq!(std::fs::read(r.lm.dirs.data.join("models/preset-ids.json.damaged")).unwrap(), b"{\"qwen\": \"/somewhere/qwen.gguf\", trunc");
    assert!(serde_json::from_slice::<serde_json::Value>(&std::fs::read(&file).unwrap()).is_ok(), "written again whole");
    let mut notices = 0;
    let _ = r.lm.library_ids(&r.lm.found());
    while let Ok(e) = events.try_recv() {
        if let kagent_core::protocol::AgentEvent::Notice { text, .. } = e {
            assert!(text.contains("kept as") && text.contains("preset-ids.json.damaged"), "{text}");
            notices += 1;
        }
    }
    assert_eq!(notices, 1, "told once");
}

/// The router counts as ready when its HTTP answers; here that HTTP is the fake in the test process, so `ensure_router` can return before
/// the child has run its first line. A test that reads what the child logged must wait for it (the gate-run failure of 2026-12-22: the log
/// file was read before the child had created it). The child here holds back its launch line until the gate file exists.
#[tokio::test]
async fn ensure_router_may_return_before_the_child_has_logged_so_a_reader_waits_for_it() {
    let (r, _fake, log, bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    let gate = bins.path().join("gate");
    let help = bins.path().join("help.txt");
    let script = format!("#!/bin/bash\nif [ \"$1\" = \"--help\" ]; then cat '{}'; exit 0; fi\nif [ \"$1\" = \"--list-devices\" ]; then printf '%s' 'Available devices:\n  Vulkan0: NVIDIA GeForce RTX 3060 (12288 MiB, 12000 MiB free)\n'; exit 0; fi\nwhile [ ! -e '{}' ]; do sleep 0.02; done\necho \"$@\" >> '{}'\n{STAYS}\n", help.display(), gate.display(), log.display());
    kagent_core::testkit::write_program(&bins.path().join("llama-server"), script);
    r.lm.ensure_router().await.unwrap();
    assert!(logged(&log).is_empty() && !log.exists(), "ready (its HTTP answers) while the child has not logged: reading the log now finds no file");
    std::fs::write(&gate, "").unwrap();
    let args = wait_logged(&log, 1).await;
    assert!(args.contains("--models-preset"), "{args}");
    r.lm.shutdown().await;
}
