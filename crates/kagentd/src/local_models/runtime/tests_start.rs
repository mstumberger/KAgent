//! Condition 3 of 13F.12: the router runs the build KAgent set up, checked again at EVERY start, in the build's own folder (a folder
//! that holds nothing a third party planted), with the router's environment allow list. The fake `llama-server` writes the folder and the
//! loader variables it was given when it starts as the router; a refused build never runs (it writes `ran` whenever it runs at all).

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::finish::NO_MODEL;
use super::tests_apply::{rg, Rg};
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
