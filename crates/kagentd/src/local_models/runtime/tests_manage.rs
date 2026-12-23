//! Update, rollback and remove (13F.9, 13F.12 conditions 4 and 5): KAgent's own router stops first, the swap is the record's atomic
//! rename, the build that becomes active is checked again, and nothing outside `<data>/llama/` or of a foreign llama-server is touched.
//! The foreign server here is a REAL process this test starts (a script named `llama-server` that sleeps) and ends itself.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::install::read_installed;
use super::tests_apply::{rg, Rg};
use super::tests_install::TAG;
use super::tests_start::installed;
use super::{Backend, Phase};
use crate::local_models::tests_router::pid_of;

const TAG2: &str = "b20002";

/// A llama-server of somebody else, running: ended and waited for when the guard drops.
struct Foreign(std::process::Child);

impl Foreign {
    fn start(dir: &Path) -> Self {
        let p = dir.join("foreign/llama-server");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        kagent_core::testkit::write_program(&p, "#!/bin/sh\nexec sleep 60\n");
        Foreign(std::process::Command::new(&p).spawn().unwrap())
    }

    fn alive(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }
}

impl Drop for Foreign {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Two builds installed (`TAG`, then `TAG2` on top), the router running on the newer one.
async fn two_builds(g: &Rg) {
    installed(g).await;
    g.publish(TAG2);
    g.r.lm.ensure_router().await.unwrap();
    let (_, id) = g.plan(TAG2).await;
    g.apply(&id, false).await.unwrap();
    g.settled().await;
}

#[tokio::test]
async fn an_update_stops_kagents_router_first_starts_the_new_build_and_leaves_a_foreign_server_alone() {
    let g = rg().await;
    let mut foreign = Foreign::start(g.r._dir.path());
    installed(&g).await;
    g.r.lm.ensure_router().await.unwrap();
    let old = pid_of(&g.r).unwrap();
    g.publish(TAG2);
    let (plan, id) = g.plan(TAG2).await;
    assert_eq!(plan["active"]["tag"], TAG, "the plan says which build it replaces");
    g.apply(&id, false).await.unwrap();
    g.settled().await;
    assert!(!kagent_core::tools::exec::group_alive(old), "the router of the old build is gone");
    let new = pid_of(&g.r).expect("the router runs again, on the new build");
    assert_ne!(new, old);
    let layout = g.r.lm.llama_layout();
    let rec = read_installed(&layout).unwrap().unwrap();
    assert_eq!((rec.active.tag.as_str(), rec.previous.map(|p| p.tag)), (TAG2, Some(TAG.to_string())));
    let cwd = std::fs::read_to_string(&g.launched).unwrap();
    assert_eq!(std::fs::canonicalize(cwd.lines().next().unwrap()).unwrap(), std::fs::canonicalize(layout.build_dir(TAG2, Backend::Cuda128).unwrap()).unwrap());
    assert!(foreign.alive(), "a foreign llama-server is never touched");
    g.r.lm.shutdown().await;
}

#[tokio::test]
async fn a_rollback_proves_the_earlier_build_stops_the_router_swaps_the_record_and_starts_again() {
    let g = rg().await;
    let mut foreign = Foreign::start(g.r._dir.path());
    two_builds(&g).await;
    let old = pid_of(&g.r).unwrap();
    let _ = std::fs::remove_file(&g.ran);
    let v = g.r.lm.setup_rollback(super::http::test_click()).await.unwrap();
    assert_eq!((v["active"]["tag"].as_str(), v["previous"]["tag"].as_str()), (Some(TAG), Some(TAG2)));
    assert!(g.ran.exists(), "the build it goes back to was run: --version is proven");
    assert!(!kagent_core::tools::exec::group_alive(old), "the router stopped before the swap");
    let layout = g.r.lm.llama_layout();
    assert_eq!(read_installed(&layout).unwrap().unwrap().active.tag, TAG);
    let new = pid_of(&g.r).expect("the router ran before, so it runs again");
    assert_ne!(new, old);
    let cwd = std::fs::read_to_string(&g.launched).unwrap();
    assert_eq!(std::fs::canonicalize(cwd.lines().next().unwrap()).unwrap(), std::fs::canonicalize(layout.build_dir(TAG, Backend::Cuda128).unwrap()).unwrap(), "it runs the earlier build");
    assert!(foreign.alive());
    // Rolling back again goes forward again.
    g.r.lm.setup_rollback(super::http::test_click()).await.unwrap();
    assert_eq!(read_installed(&layout).unwrap().unwrap().active.tag, TAG2);
    g.r.lm.shutdown().await;
}

#[tokio::test]
async fn a_rollback_to_a_build_that_fails_its_check_changes_nothing_and_leaves_the_router_up() {
    let g = rg().await;
    let click = super::http::test_click;
    // No earlier build at all.
    installed(&g).await;
    assert!(format!("{:?}", g.r.lm.setup_rollback(click()).await.unwrap_err()).contains("no earlier build"));
    g.publish(TAG2);
    g.r.lm.ensure_router().await.unwrap();
    let (_, id) = g.plan(TAG2).await;
    g.apply(&id, false).await.unwrap();
    g.settled().await;
    let layout = g.r.lm.llama_layout();
    let before = std::fs::read_to_string(layout.installed_file()).unwrap();
    let pid = pid_of(&g.r).unwrap();
    // The earlier build was changed since it was placed.
    let prev = layout.build_dir(TAG, Backend::Cuda128).unwrap();
    std::fs::set_permissions(prev.join("LICENSE"), std::fs::Permissions::from_mode(0o664)).unwrap();
    let _ = std::fs::remove_file(&g.ran);
    let e = g.r.lm.setup_rollback(click()).await.unwrap_err();
    assert!(format!("{e:?}").contains("KAgent's llama.cpp build"), "{e:?}");
    assert_eq!(std::fs::read_to_string(layout.installed_file()).unwrap(), before, "the record is unchanged");
    assert!(!g.ran.exists() && pid_of(&g.r) == Some(pid) && kagent_core::tools::exec::group_alive(pid), "nothing ran and the router was not stopped");
    g.r.lm.shutdown().await;
}

#[tokio::test]
async fn remove_deletes_only_the_builds_the_staging_and_the_record_and_follows_no_link() {
    let g = rg().await;
    let mut foreign = Foreign::start(g.r._dir.path());
    let dir = installed(&g).await;
    g.r.lm.ensure_router().await.unwrap();
    let work = g.r._dir.path();
    // What must stay: a link out of builds/, a program on PATH, the owner's unit, the owner's models.
    let outside = work.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), "mine").unwrap();
    std::os::unix::fs::symlink(&outside, g.r.lm.llama_layout().builds().join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("linked-folder")).ok();
    let pathbin = work.join("pathbin/llama-server");
    std::fs::create_dir_all(pathbin.parent().unwrap()).unwrap();
    kagent_core::testkit::write_program(&pathbin, "#!/bin/sh\nexit 0\n");
    let unit = work.join("units/llama-cpp-router.service");
    std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
    std::fs::write(&unit, "[Service]\nExecStart=/x/llama-server\n").unwrap();
    let model = g.r.lm.models_dir().join("x/tiny.gguf");
    assert!(model.exists());
    let layout = g.r.lm.llama_layout();
    std::fs::write(layout.staging().join("left-over.tar.gz"), "x").unwrap();
    g.r.lm.setup_remove(super::http::test_click()).await.unwrap();
    assert!(!layout.builds().exists() && !layout.staging().exists() && !layout.installed_file().exists());
    assert!(layout.root.is_dir(), "the folder itself stays");
    assert!(outside.join("keep.txt").exists(), "a link inside was removed, never followed");
    assert!(pathbin.exists() && unit.exists() && model.exists(), "PATH, the unit and the models are untouched");
    assert!(foreign.alive(), "a foreign llama-server is never touched");
    assert!(pid_of(&g.r).is_none(), "KAgent's router stopped");
    assert!(matches!(g.r.lm.llama_lookup(), crate::local_models::router_binary::Binary::Missing));
}

#[tokio::test]
async fn remove_refuses_a_linked_folder_and_a_running_setup() {
    let g = rg().await;
    installed(&g).await;
    let layout = g.r.lm.llama_layout();
    // A running setup.
    *g.r.lm.setup.phase.lock().unwrap() = Phase::Installing;
    assert!(g.r.lm.setup_remove(super::http::test_click()).await.is_err() && g.r.lm.setup_rollback(super::http::test_click()).await.is_err());
    *g.r.lm.setup.phase.lock().unwrap() = Phase::Idle;
    // `<data>/llama` is itself a link: nothing behind it is removed.
    let real = g.r._dir.path().join("real-llama");
    std::fs::rename(&layout.root, &real).unwrap();
    std::os::unix::fs::symlink(&real, &layout.root).unwrap();
    let e = g.r.lm.setup_remove(super::http::test_click()).await.unwrap_err();
    assert!(format!("{e:?}").contains("is a link"), "{e:?}");
    assert!(real.join("builds").is_dir() && real.join("installed.json").is_file());
}
