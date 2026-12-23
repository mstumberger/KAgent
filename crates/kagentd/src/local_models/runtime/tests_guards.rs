//! Guards the second review found proven only by reading (each of these fails when its guard is removed, checked by removal): the install
//! compares the release it reads again with the plan the owner approved, and condition 5 (13F.12) against a REAL foreign process that
//! detection sees: it is alive after the setup, the update, the rollback and the remove, and it received nothing.

use std::path::Path;

use serde_json::json;

use super::tests_apply::{cuda_facts, rg, rg_with, Rg};
use super::tests_detect::machine_for;
use super::tests_install::{sha, TAG};
use super::tests_start::installed;
use super::{Fixed, Phase};
use crate::local_models::tests::gpu;
use crate::local_models::Hardware;

const TAG2: &str = "b20002";

#[tokio::test]
async fn a_release_that_changed_after_the_plan_was_shown_installs_nothing() {
    let g = rg().await;
    g.publish(TAG);
    let (plan, id) = g.plan(TAG).await;
    g.hub.slow(true);
    g.apply(&id, false).await.unwrap();
    // The release is replaced while the archives come down: same names and sizes, other digests (what a re-published release would say).
    let assets: Vec<_> = plan["assets"].as_array().unwrap().iter().map(|a| json!({"name": a["name"], "size": a["size"], "digest": format!("sha256:{}", sha(b"another")), "browser_download_url": "https://evil.example/x"})).collect();
    g.hub.json(&format!("/repos/ggml-org/llama.cpp/releases/tags/{TAG}"), 200, json!({"tag_name": TAG, "draft": false, "assets": assets}));
    g.hub.slow(false);
    let phase = g.settled().await;
    assert!(matches!(&phase, Phase::Failed(why) if why.contains("not the one the plan showed")), "{phase:?}");
    assert!(super::install::read_installed(&g.r.lm.llama_layout()).unwrap().is_none(), "nothing was installed");
    assert!(!g.r.lm.llama_layout().builds().exists() || std::fs::read_dir(g.r.lm.llama_layout().builds()).unwrap().next().is_none());
    g.r.lm.shutdown().await;
}

/// A llama-server of somebody else, a real process in its own process group that writes down every signal it gets.
struct Foreign {
    child: std::process::Child,
    log: std::path::PathBuf,
}

impl Foreign {
    fn start(dir: &Path) -> Self {
        let (program, log) = (dir.join("foreign/llama-server"), dir.join("foreign/got"));
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        let traps: String = ["TERM", "HUP", "INT", "QUIT", "USR1", "USR2", "CONT"].iter().map(|s| format!("trap 'echo {s} >> \"{}\"' {s}\n", log.display())).collect();
        kagent_core::testkit::write_program(&program, format!("#!/bin/sh\n{traps}while true; do sleep 0.1; done\n"));
        let child = std::os::unix::process::CommandExt::process_group(std::process::Command::new(&program).stdin(std::process::Stdio::null()), 0).spawn().unwrap();
        Foreign { child, log }
    }

    /// Alive, and nothing came to it.
    fn untouched(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none() && std::fs::read_to_string(&self.log).unwrap_or_default().is_empty()
    }
}

impl Drop for Foreign {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn rg_roomy() -> Rg {
    rg_with(|m| m.hardware = Hardware::Fixed { gpu: gpu(24000, 100_000), ram_total_mb: 64000 }).await
}

#[tokio::test]
async fn a_foreign_server_that_detection_sees_is_alive_and_gets_nothing_through_setup_update_rollback_and_remove() {
    let g = rg_roomy().await;
    let mut foreign = Foreign::start(g.r._dir.path());
    let pid = foreign.child.id();
    // Detection reads a made-up `/proc` in which the owner's router IS this process; `nvidia-smi` says it holds 20 GB.
    let root = g.r._dir.path().join("proc");
    machine_for(&root, &g.r.lm.presets_file(), pid);
    *g.r.lm.setup.fixed.lock().unwrap() = Some(Fixed { facts: cuda_facts(), proc_root: Some(root), compute_apps: Some(format!("{pid}, 20000\n")), ..Default::default() });
    let seen = g.r.lm.runtime_view().await;
    assert_eq!((seen["foreign"][0]["pid"].as_u64(), seen["foreign"][0]["vramMb"].as_u64()), (Some(u64::from(pid)), Some(20000)), "detection sees the process: {seen}");
    // Setup (the load test runs, there is room), update, rollback, remove.
    installed(&g).await;
    assert!(g.r.lm.setup.report.lock().unwrap().clone().unwrap()["loadTest"]["result"] == "passed");
    assert!(foreign.untouched(), "after the setup");
    g.publish(TAG2);
    let (_, id) = g.plan(TAG2).await;
    g.apply(&id, false).await.unwrap();
    g.settled().await;
    assert!(foreign.untouched(), "after the update");
    g.r.lm.setup_rollback(super::http::test_click()).await.unwrap();
    assert!(foreign.untouched(), "after the rollback");
    g.r.lm.setup_remove(super::http::test_click()).await.unwrap();
    assert!(foreign.untouched(), "after the remove");
    // The proof that the probe sees what it should: a signal sent to it is written down (the test itself, by its pid).
    let _ = std::process::Command::new("/bin/kill").args(["-USR1", &pid.to_string()]).status();
    for _ in 0..100 {
        if !foreign.untouched() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(std::fs::read_to_string(&foreign.log).unwrap_or_default().contains("USR1"), "the log would show a signal");
    g.r.lm.shutdown().await;
}

/// S10 of the second review: a build folder that is itself a link is refused, and a link named `<x>.old` is not put back.
#[tokio::test]
async fn a_build_folder_that_is_a_link_is_refused_and_a_linked_old_name_is_left_alone() {
    let g = rg().await;
    let dir = installed(&g).await;
    let layout = g.r.lm.llama_layout();
    let real = layout.builds().join("real-copy");
    std::fs::rename(&dir, &real).unwrap();
    std::os::unix::fs::symlink(&real, &dir).unwrap();
    let _ = std::fs::remove_file(&g.ran);
    match g.r.lm.own_build().unwrap() {
        crate::local_models::router_binary::Binary::Refused { why, .. } => assert!(why.contains("its folder is a link"), "{why}"),
        other => panic!("a linked build folder is refused: {other:?}"),
    }
    assert!(g.r.lm.ensure_router().await.is_err() && !g.ran.exists(), "and never run");
    // A link called `<x>.old` where no folder of that name stands is left as it is.
    std::fs::remove_file(&dir).unwrap();
    let old = layout.builds().join("b20009-cpu.old");
    std::os::unix::fs::symlink(&real, &old).unwrap();
    super::install::recover(&layout);
    assert!(std::fs::symlink_metadata(&old).is_ok() && !layout.builds().join("b20009-cpu").exists());
    g.r.lm.shutdown().await;
}
