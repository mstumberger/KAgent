//! S1 and S2 of the second review: what a start-up does with a half-finished install and the lock, only after the port is bound and never
//! under a live other daemon; and two applies in a row (a double click, a second tab) start exactly one setup.

use std::sync::atomic::Ordering;

use super::tests_apply::{rg, Rg};
use super::tests_install::TAG;
use crate::local_models::migrate::journal;

/// The body of a lock held by the process `pid` (its start time as the migration's lock writes it).
fn lock_of(pid: u32, start: Option<u64>) -> String {
    serde_json::json!({"pid": pid, "start": start}).to_string()
}

/// A `.old` folder with no folder of its name next to it (the state a crash between the two renames of `place` leaves), a `.unpacking` folder.
fn crashed(g: &Rg) -> (std::path::PathBuf, std::path::PathBuf) {
    let layout = g.r.lm.llama_layout();
    layout.ensure().unwrap();
    let (old, unpack) = (layout.builds().join("b20001-cuda-12.8.old"), layout.staging().join("b20001-cuda-12.8.unpacking"));
    std::fs::create_dir_all(&old).unwrap();
    std::fs::create_dir_all(&unpack).unwrap();
    (old, unpack)
}

#[tokio::test]
async fn start_up_changes_nothing_under_a_live_other_daemons_lock_and_recovers_after_a_dead_one() {
    let g = rg().await;
    let layout = g.r.lm.llama_layout();
    let (old, unpack) = crashed(&g);
    // Another daemon on the same data folder is installing (here the test's parent process: alive, with its real start time).
    let parent = std::os::unix::process::parent_id();
    let body = lock_of(parent, journal::start_time(parent));
    std::fs::write(layout.lock_file(), &body).unwrap();
    g.r.lm.recover_setup();
    assert!(old.is_dir() && unpack.is_dir(), "nothing was put back or removed");
    assert!(!layout.builds().join("b20001-cuda-12.8").exists());
    assert_eq!(std::fs::read_to_string(layout.lock_file()).unwrap(), body, "its lock stays");
    // The same pid with another start time is a dead daemon's (the pid was reused): recovered, the lock goes.
    std::fs::write(layout.lock_file(), lock_of(parent, Some(1))).unwrap();
    g.r.lm.recover_setup();
    assert!(layout.builds().join("b20001-cuda-12.8").is_dir() && !old.exists() && !unpack.exists());
    assert!(!layout.lock_file().exists());
    // A lock of this very process (the previous daemon of this data folder had the same pid after a restart): taken over; an old one with no
    // start time, or a text that is not a lock, is stale.
    for stale in [lock_of(std::process::id(), journal::start_time(std::process::id())), "4242".to_string(), lock_of(4_294_967_290, Some(5)), "{".to_string()] {
        std::fs::write(layout.lock_file(), &stale).unwrap();
        g.r.lm.recover_setup();
        assert!(!layout.lock_file().exists(), "{stale}");
    }
}

#[tokio::test]
async fn the_setup_lock_is_taken_over_when_it_is_stale_and_refused_when_a_live_process_holds_it() {
    let g = rg().await;
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    let layout = g.r.lm.llama_layout();
    layout.ensure().unwrap();
    let parent = std::os::unix::process::parent_id();
    std::fs::write(layout.lock_file(), lock_of(parent, journal::start_time(parent))).unwrap();
    let e = g.apply(&id, false).await.unwrap_err();
    assert!(format!("{e:?}").contains("another KAgent"), "{e:?}");
    assert!(g.r.lm.llama_rows().is_empty() && g.r.lm.setup.plan.lock().unwrap().is_none() && !*g.r.lm.setup.applying.lock().unwrap(), "nothing started, the flag is down");
    // A live pid with a wrong start time: the pid was reused, the lock is stale.
    std::fs::write(layout.lock_file(), lock_of(parent, Some(1))).unwrap();
    g.apply(&id, false).await.unwrap();
    g.settled().await;
    g.r.lm.shutdown().await;
}

#[test]
fn recovery_runs_after_the_port_is_bound_and_the_wiring_in_main_recovers_nothing() {
    let server = include_str!("../../server.rs");
    let serve = &server[server.find("pub async fn serve(").unwrap()..];
    let (bind, recover) = (serve.find("TcpListener::bind(").unwrap(), serve.find("recover_setup()").unwrap());
    assert!(bind < recover, "the setup's recovery must come after the bind");
    // The start-up wiring is main.rs and the phases it calls (boot.rs, boot/): none of them recovers.
    for wiring in [include_str!("../../main.rs"), include_str!("../../app_state.rs"), include_str!("../../boot.rs"), include_str!("../../boot/logs.rs"), include_str!("../../boot/stores.rs"), include_str!("../../boot/tools.rs"), include_str!("../../boot/agent.rs"), include_str!("../../boot/services.rs")] {
        assert!(!wiring.contains("recover_setup()"), "main.rs must not recover before the port is bound");
    }
    let hook = include_str!("hook.rs");
    let connect = &hook[hook.find("pub fn connect_setup").unwrap()..hook.find("pub fn recover_setup").unwrap()];
    assert!(!connect.contains("recover(") && !connect.contains("release_lock("), "connect_setup (called before the bind) changes nothing on disk");
}

#[tokio::test]
async fn two_applies_at_once_start_one_setup_and_the_second_changes_nothing() {
    let g = rg().await;
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    g.hub.slow(true);
    let (a, b) = tokio::join!(g.apply(&id, true), g.apply(&id, true));
    let refused = match (a, b) {
        (Ok(()), Err(e)) | (Err(e), Ok(())) => e,
        other => panic!("exactly one apply starts: {other:?}"),
    };
    assert!(format!("{refused:?}").contains("already running"), "{refused:?}");
    // The first one's plan, lock and downloads are still there.
    assert!(g.r.lm.setup.plan.lock().unwrap().is_some() && g.r.lm.llama_layout().lock_file().exists());
    assert_eq!(g.r.lm.llama_rows().len(), 2, "one download per archive, not a second set");
    g.hub.slow(false);
    g.settled().await;
    let report = g.r.lm.setup.report.lock().unwrap().clone().unwrap();
    assert_eq!(report["loadTest"]["result"], "passed", "{report}");
    assert!(super::install::read_installed(&g.r.lm.llama_layout()).unwrap().is_some(), "the setup installed");
    assert_eq!(g.ticks.load(Ordering::SeqCst), 1, "one setup, one tick");
    assert!(!*g.r.lm.setup.applying.lock().unwrap(), "the flag is down again");
    g.r.lm.shutdown().await;
}
