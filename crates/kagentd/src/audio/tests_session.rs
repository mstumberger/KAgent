//! The one slot of the daemon's session, and the order of the closes on stop.

use std::time::Duration;

use async_trait::async_trait;
use kagent_core::testkit::write_program;
use tokio::sync::mpsc;

use super::bridge::{self, Control, Opts};
use super::session::{Daemon, StartError};
use super::Sink;

#[test]
fn a_second_start_is_busy_at_once_and_a_failed_start_frees_the_slot() {
    let d = Daemon::default();
    let ctl = Control::default();
    let first = d.reserve(&ctl).expect("the first start takes the slot");
    assert!(d.running(), "the slot is taken before anything is loaded or started");
    assert_eq!(d.reserve(&Control::default()).err(), Some(StartError::Busy), "a second start is busy");
    drop(first);
    assert!(!d.running(), "a start that failed frees the slot");
    let again = d.reserve(&Control::default()).expect("free again");
    again.commit();
    assert!(d.running(), "a committed slot stays until the session ends");
    assert_eq!(d.reserve(&Control::default()).err(), Some(StartError::Busy));
    assert!(d.stop(), "a stop reaches a session that is still starting");
}

struct StuckClose;

#[async_trait]
impl Sink for StuckClose {
    async fn write(&mut self, _pcm: &[i16], _rate: u32) -> Result<(), String> {
        Ok(())
    }
    async fn flush(&mut self) {}
    async fn close(&mut self) {
        std::future::pending::<()>().await;
    }
}

/// On stop the recorder's own close ends `pw-record` before the player's task is waited for: a player that never closes does not keep the
/// microphone open.
#[tokio::test]
async fn the_recorder_is_closed_before_the_player_task_is_waited_for() {
    let d = tempfile::tempdir().unwrap();
    write_program(d.path().join("pw-record"), "#!/bin/sh\nd=$(dirname \"$0\")\necho $$ > \"$d/record.pid\"\nwhile true; do head -c 1280 /dev/zero; sleep 0.02; done\n");
    write_program(d.path().join("pw-play"), "#!/bin/sh\nexec cat > /dev/null\n");
    let programs = kagent_core::platform::audio::find(Some(d.path())).unwrap();
    let source = super::pw::PwSource::start(&programs, "").unwrap();
    let (_out, out_rx) = mpsc::unbounded_channel();
    let ctl = Control::default();
    let opts = Opts { half_duplex: false, locked: std::sync::Arc::new(|| Box::pin(async { Some(false) })), lock_every: Duration::from_secs(60) };
    let b = bridge::start(Box::new(source), Box::new(StuckClose), out_rx, std::sync::Arc::new(|_| {}), ctl.clone(), opts);
    for _ in 0..100 {
        if d.path().join("record.pid").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pid = std::fs::read_to_string(d.path().join("record.pid")).unwrap().trim().to_string();
    ctl.cancel.cancel();
    let mut gone = false;
    for _ in 0..50 {
        if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(gone, "pw-record is still there while the player's close blocks");
    assert!(!b.task.is_finished(), "the task is still waiting for the player: the recorder did not wait for it");
    b.task.abort();
}

#[test]
fn a_second_daemon_runs_no_daemon_audio_except_with_a_tests_fake_programs() {
    use super::session::allowed_here;
    assert!(allowed_here(false, false), "the owner's daemon");
    assert!(!allowed_here(true, false), "a second daemon (another KAGENT_HOME) would break the first one's session");
    assert!(allowed_here(true, true), "a test's daemon with fake programs touches nobody's audio");
}

fn start_rig() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    write_program(d.path().join("pw-record"), "#!/bin/sh\nd=$(dirname \"$0\")\necho $$ > \"$d/record.pid\"\nexec sleep 30\n");
    write_program(d.path().join("pw-play"), "#!/bin/sh\nexec cat > /dev/null\n");
    write_program(d.path().join("pactl"), "#!/bin/sh\nd=$(dirname \"$0\")\necho \"$*\" >> \"$d/pactl.log\"\ncase \"$1\" in\n  load-module) sleep 1; echo 42 ;;\n  list) cat \"$d/$2-$3.txt\" 2>/dev/null ;;\nesac\n");
    std::fs::write(d.path().join("short-sources.txt"), "7\tkagent_aec_source\tPipeWire\ts16le\tRUNNING\n").unwrap();
    std::fs::write(d.path().join("short-sinks.txt"), "8\tkagent_aec_sink\tPipeWire\ts16le\tRUNNING\n").unwrap();
    d
}

fn unlocked() -> bridge::Locked {
    std::sync::Arc::new(|| Box::pin(async { Some(false) }))
}

/// S4 of the second review: a Stop while the module loads (or after it) aborts the start: no recorder is ever spawned, the module is
/// unloaded. The control run without a Stop spawns it.
#[tokio::test]
async fn a_stop_during_the_start_means_no_recorder_is_ever_spawned() {
    use super::session::open_audio;
    let programs = |d: &std::path::Path| kagent_core::platform::audio::find(Some(d)).unwrap();
    // Control: no Stop, the recorder starts.
    let d = start_rig();
    let ctl = Control::default();
    let opened = open_audio(&ctl, programs(d.path()), &true, "", "", &unlocked()).await.expect("a start nobody stopped opens");
    for _ in 0..100 {
        if d.path().join("record.pid").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(d.path().join("record.pid").exists(), "the control run spawned the recorder");
    let (mut source, mut sink) = (opened.source, opened.sink);
    source.close().await;
    sink.close().await;
    if let Some(a) = opened.aec {
        a.unload().await;
    }
    // Stop while `pactl load-module` runs (it takes a second).
    let d = start_rig();
    let ctl = Control::default();
    let cancel = ctl.cancel.clone();
    let log = d.path().join("pactl.log");
    tokio::spawn(async move {
        // The Stop comes once `load-module` has begun (it takes a second), however slow the runner is.
        for _ in 0..500 {
            if log.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        cancel.cancel();
    });
    let r = open_audio(&ctl, programs(d.path()), &true, "", "", &unlocked()).await;
    assert_eq!(r.err(), Some(StartError::Stopped));
    assert!(!d.path().join("record.pid").exists(), "no recorder was spawned after the Stop");
    let log = std::fs::read_to_string(d.path().join("pactl.log")).unwrap();
    assert!(log.lines().any(|l| l == "unload-module 42"), "the module was unloaded: {log}");
    // Stop before anything: not even the module is loaded.
    let d = start_rig();
    let ctl = Control::default();
    ctl.cancel.cancel();
    assert_eq!(open_audio(&ctl, programs(d.path()), &true, "", "", &unlocked()).await.err(), Some(StartError::Stopped));
    assert!(!d.path().join("pactl.log").exists() && !d.path().join("record.pid").exists());
}
