//! Condition 3 of 13F.12: the router runs the build KAgent set up, checked again at EVERY start, in the build's own folder (a folder
//! that holds nothing a third party planted), with the router's environment allow list. The fake `llama-server` writes the folder and the
//! loader variables it was given when it starts as the router; a refused build never runs (it writes `ran` whenever it runs at all).

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::finish::NO_MODEL;
use super::tests_apply::{program, rg, rg_with, Rg};
use super::tests_install::TAG;
use crate::local_models::tests_router::pid_of;

/// The setup applied for `TAG`; the build's folder.
pub(super) async fn installed(g: &Rg) -> PathBuf {
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, false).await.unwrap();
    g.settled().await;
    g.r.lm.llama_layout().build_dir(TAG, super::Backend::Cuda128).unwrap()
}

#[tokio::test]
async fn the_router_runs_in_its_builds_folder_with_no_loader_variable() {
    let g = rg().await;
    let dir = installed(&g).await;
    let said = std::fs::read_to_string(&g.launched).expect("the router was started for the load test");
    let mut lines = said.lines();
    let cwd = lines.next().unwrap();
    assert_eq!(std::fs::canonicalize(cwd).unwrap(), std::fs::canonicalize(&dir).unwrap(), "its current folder is the build's own, not the daemon's or the models folder");
    let vars: Vec<&str> = lines.take_while(|l| *l != "end").collect();
    assert!(vars.is_empty(), "no loader or ggml variable reaches the router: {vars:?}");
}

#[tokio::test]
async fn a_build_changed_after_the_install_is_refused_at_every_start_and_never_run() {
    let g = rg().await;
    let dir = installed(&g).await;
    type Step = Box<dyn Fn()>;
    let tampers: Vec<(&str, Step, Step)> = vec![
        ("group-writable file", Box::new({ let d = dir.clone(); move || std::fs::set_permissions(d.join("LICENSE"), std::fs::Permissions::from_mode(0o664)).unwrap() }), Box::new({ let d = dir.clone(); move || std::fs::set_permissions(d.join("LICENSE"), std::fs::Permissions::from_mode(0o644)).unwrap() })),
        ("planted link", Box::new({ let d = dir.clone(); move || std::os::unix::fs::symlink("/etc/passwd", d.join("libplanted.so")).unwrap() }), Box::new({ let d = dir.clone(); move || std::fs::remove_file(d.join("libplanted.so")).unwrap() })),
        ("setuid file", Box::new({ let d = dir.clone(); move || std::fs::set_permissions(d.join("LICENSE"), std::fs::Permissions::from_mode(0o4755)).unwrap() }), Box::new({ let d = dir.clone(); move || std::fs::set_permissions(d.join("LICENSE"), std::fs::Permissions::from_mode(0o644)).unwrap() })),
        ("a folder others can write", Box::new({ let d = dir.clone(); move || std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o757)).unwrap() }), Box::new({ let d = dir.clone(); move || std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap() })), // not a program
    ];
    for (what, tamper, repair) in tampers {
        g.r.lm.stop_router().await;
        let _ = (std::fs::remove_file(&g.ran), std::fs::remove_file(&g.launched));
        tamper();
        let e = g.r.lm.ensure_router().await.unwrap_err();
        assert!(e.contains("KAgent's llama.cpp build"), "{what}: {e}");
        assert!(!g.ran.exists() && !g.launched.exists(), "{what}: a refused build never runs");
        assert!(pid_of(&g.r).is_none(), "{what}: no router");
        repair();
        g.r.lm.ensure_router().await.unwrap_or_else(|e| panic!("{what}: repaired, it starts again: {e}"));
        assert!(pid_of(&g.r).is_some());
    }
    g.r.lm.shutdown().await;
}

#[tokio::test]
async fn the_end_of_the_setup_reports_a_library_with_no_model_and_a_build_that_cannot_run_as_a_router() {
    // No model in the library: the build is in place, the load test says it was skipped and why.
    let g = rg().await;
    std::fs::remove_file(g.r.lm.models_dir().join("x/tiny.gguf")).unwrap();
    installed(&g).await;
    let report = g.r.lm.setup.report.lock().unwrap().clone().unwrap();
    assert_eq!((report["loadTest"]["result"].as_str(), report["loadTest"]["why"].as_str()), (Some("skipped"), Some(NO_MODEL)), "{report}");
    assert_eq!(report["router"]["state"], "running");
    // A llama-server without `--models-preset` cannot be the router: the build stays installed, the report says so.
    let g = rg().await;
    std::fs::write(&g.help, "usage: llama-server [options]\n").unwrap();
    installed(&g).await;
    let report = g.r.lm.setup.report.lock().unwrap().clone().unwrap();
    assert_eq!(report["router"]["state"], "failed", "{report}");
    assert!(report["router"]["why"].as_str().unwrap().contains("--models-preset") && report["loadTest"].is_null());
    assert!(super::install::read_installed(&g.r.lm.llama_layout()).unwrap().is_some());
}

#[tokio::test]
async fn a_router_started_only_for_the_load_test_goes_down_again_unless_the_owner_ticked() {
    let g = rg().await;
    installed(&g).await;
    assert!(g.r.lm.router_access().is_none(), "the router the setup started for its test is stopped again");
    let g = rg().await;
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, true).await.unwrap();
    g.settled().await;
    assert!(g.r.lm.router_access().is_some(), "with the tick the router stays up");
    g.r.lm.shutdown().await;
}

/// M1 of the second review: a router that runs a `llama-server` found on PATH when the first install finishes is stopped and started again
/// from the new build: the report's router and load test belong to the build just installed.
#[tokio::test]
async fn a_router_that_ran_from_path_before_the_first_install_is_restarted_from_the_new_build() {
    let g = rg_with(|m| {
        let path = m.dirs.data.parent().unwrap().join("pathbin");
        std::fs::create_dir_all(&path).unwrap();
        m.router_cfg.search_path = true;
        m.router_cfg.path_var = Some(path.into_os_string());
    })
    .await;
    let (old_ran, old_launched) = (g.r._dir.path().join("old-ran"), g.r._dir.path().join("old-launched"));
    kagent_core::testkit::write_program(g.r._dir.path().join("pathbin/llama-server"), program(&old_ran, &old_launched, &g.help, 1));
    g.r.lm.ensure_router().await.expect("the router starts from the PATH program");
    let old_pid = pid_of(&g.r).unwrap();
    let old_cwd = std::fs::read_to_string(&old_launched).unwrap();
    assert!(old_cwd.lines().next().unwrap().ends_with("pathbin"), "it was started from the PATH program: {old_cwd}");
    assert!(!g.launched.exists(), "the new build has not run as a server yet");
    let dir = installed(&g).await;
    let new_pid = pid_of(&g.r);
    assert!(new_pid.is_some() && new_pid != Some(old_pid), "the router that answers is a new process, not the old one");
    assert!(!kagent_core::tools::exec::group_alive(old_pid), "the old router was stopped");
    let said = std::fs::read_to_string(&g.launched).expect("the new build ran as the router");
    assert_eq!(std::fs::canonicalize(said.lines().next().unwrap()).unwrap(), std::fs::canonicalize(&dir).unwrap());
    let report = g.r.lm.setup.report.lock().unwrap().clone().unwrap();
    assert_eq!((report["router"]["state"].as_str(), report["loadTest"]["result"].as_str()), (Some("running"), Some("passed")), "{report}");
    g.r.lm.shutdown().await;
}

/// S4: `routerAtStart` is turned on only when the router started from the new build and the load test passed or was skipped for a stated reason.
#[tokio::test]
async fn router_at_start_is_turned_on_only_after_a_router_that_started_and_a_load_test_that_did_not_fail() {
    // The router cannot start (a build with no `--models-preset`): the setting stays, the report says why.
    let g = rg().await;
    std::fs::write(&g.help, "usage: llama-server [options]\n").unwrap();
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, true).await.unwrap();
    g.settled().await;
    let report = g.r.lm.setup.report.lock().unwrap().clone().unwrap();
    assert_eq!((g.ticks.load(std::sync::atomic::Ordering::SeqCst), report["routerAtStart"].clone()), (0, false.into()), "{report}");
    assert!(report["note"].as_str().unwrap().contains("did not start from the new build"), "{report}");
    // The load test fails: the setting stays, the report says so, and the router the setup started for the test is stopped.
    let g = rg().await;
    g.fake.fail_chat("out of memory");
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, true).await.unwrap();
    g.settled().await;
    let report = g.r.lm.setup.report.lock().unwrap().clone().unwrap();
    assert_eq!((report["loadTest"]["result"].as_str(), g.ticks.load(std::sync::atomic::Ordering::SeqCst), report["routerAtStart"].clone()), (Some("failed"), 0, false.into()), "{report}");
    assert!(report["note"].as_str().unwrap().contains("load test failed"), "{report}");
    assert!(g.r.lm.router_access().is_none());
    // No model in the library (skipped for a stated reason): the setting is turned on.
    let g = rg().await;
    std::fs::remove_file(g.r.lm.models_dir().join("x/tiny.gguf")).unwrap();
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, true).await.unwrap();
    g.settled().await;
    let report = g.r.lm.setup.report.lock().unwrap().clone().unwrap();
    assert_eq!((report["loadTest"]["result"].as_str(), g.ticks.load(std::sync::atomic::Ordering::SeqCst), report["routerAtStart"].clone()), (Some("skipped"), 1, true.into()), "{report}");
    g.r.lm.shutdown().await;
}

/// S6 of the second review: the unit path of the router start, with a FAKE `systemd-run` found on the seam's PATH (never the real one): the
/// arguments KAgent passes are the scope's, the router runs behind it, and a `systemd-run` that others can write is refused (no scope).
/// The answer of a daemon that runs under systemd, for the test of the scope path.
fn under_systemd() -> bool {
    true
}

#[tokio::test]
async fn the_router_started_under_systemd_goes_through_a_scope_with_the_arguments_kagent_gives() {
    let g = rg_with(|m| {
        let base = m.dirs.data.parent().unwrap().to_path_buf();
        for d in ["scopebin", "serverbin"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        m.router_cfg.scoped = under_systemd;
        m.router_cfg.path_var = Some(base.join("scopebin").into_os_string());
        m.router_cfg.bin = Some(base.join("serverbin/llama-server"));
    })
    .await;
    let dir = g.r._dir.path().to_path_buf();
    let (ran, launched, rec) = (dir.join("fake-ran"), dir.join("fake-launched"), dir.join("scope-args"));
    kagent_core::testkit::write_program(dir.join("serverbin/llama-server"), program(&ran, &launched, &g.help, 1));
    // The fake `systemd-run`: answers the version and help questions KAgent asks first, records its arguments (one per line), drops its own
    // options up to `--`, and runs the command it was given.
    let fake = format!("#!/bin/sh\ncase \"$1\" in\n--version) echo 'systemd 258 (fake)'; exit 0;;\n--help) echo 'systemd-run --expand-environment=BOOL'; exit 0;;\nesac\nprintf '%s\\n' \"$@\" > '{}'\nwhile [ \"$1\" != \"--\" ]; do shift; done\nshift\nexec \"$@\"\n", rec.display());
    kagent_core::testkit::write_program(dir.join("scopebin/systemd-run"), &fake);
    g.r.lm.ensure_router().await.expect("the router starts behind the fake scope");
    wait_for(&launched).await;
    let args: Vec<String> = std::fs::read_to_string(&rec).unwrap().lines().map(str::to_string).collect();
    assert_eq!(args[..5], ["--user", "--scope", "--collect", "--quiet", "--description=KAgent llama.cpp router"], "{args:?}");
    let at = args.iter().position(|a| a == "--").expect("the scope's options end with --");
    assert!(args[at + 1..].iter().any(|a| a.ends_with("serverbin/llama-server")) && args[at + 1..].contains(&"--models-preset".to_string()), "the router's own command follows: {args:?}");
    let key = std::fs::read_to_string(g.r.lm.key_file()).unwrap();
    assert!(key.trim().len() > 8 && !args.iter().any(|a| a.contains(key.trim())), "the key is in a file, never on the scope's command line: {args:?}");
    wait_for(&launched).await;
    assert!(launched.exists(), "the router ran behind the scope");
    g.r.lm.stop_router().await;
    // A `systemd-run` that other users can write (mode 757) is not used: the router starts without a scope.
    std::fs::set_permissions(dir.join("scopebin/systemd-run"), std::os::unix::fs::PermissionsExt::from_mode(0o757)).unwrap(); // not a program
    let _ = (std::fs::remove_file(&rec), std::fs::remove_file(&launched));
    g.r.lm.ensure_router().await.expect("it still starts");
    wait_for(&launched).await;
    assert!(!rec.exists(), "the untrusted systemd-run never ran");
    assert!(launched.exists(), "the router ran without a scope");
    g.r.lm.shutdown().await;
}

/// The fake router answers `/health` at once, so the program that stands behind it may not have written its marker yet: wait for the file.
async fn wait_for(path: &std::path::Path) {
    for _ in 0..200 {
        if path.exists() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}
