//! Stops, retries and failed saves of a backtest (workflows.md sections 32.4 and 32.5).

use std::fs::Permissions;
use std::io::ErrorKind;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use kagent_core::platform::open_flags::O_NONBLOCK;
use kagent_core::workflow::backtest::{BacktestState, DiskFree, ItemState, GIB};
use kagent_core::workflow::{Engine, RunState};
use serde_json::{json, Value};

use super::backtest_run::*;
use super::evalset::repo;
use super::rig::*;
use super::worktree::{git, REPORT};

fn replays(engine: &Engine) -> Vec<kagent_core::workflow::Run> {
    engine.list(None).into_iter().filter(|r| r.backtest.is_some()).collect()
}

#[tokio::test]
async fn a_failed_task_of_a_replay_is_not_retried() {
    let (w, _) = set_of(&["one"]).await;
    w.model.script("Implement T1: Title T1", vec![fail("the model fell over")]);
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    let done = until_state(&w, &b.id, BacktestState::Done).await;
    let replay = done.items[0].replay.clone().unwrap();
    let why = w.engine.retry_task(&replay, "T1").await.expect_err("refused").to_string();
    assert!(why.contains("start a new backtest"), "{why}");
    assert_eq!(w.run(&replay).state, RunState::Failed);
}

/// The figure of free space that, when it is read, takes the right to write from a folder: the next save there fails.
struct Locks(PathBuf);

impl DiskFree for Locks {
    fn free_bytes(&self, _path: &Path) -> Option<u64> {
        std::fs::set_permissions(&self.0, Permissions::from_mode(0o500)).unwrap(); // not a program
        Some(500 * GIB)
    }
}

#[tokio::test]
async fn a_backtest_that_cannot_be_saved_after_a_start_stops_its_replay_and_halts() {
    let (w, _) = set_of(&["one"]).await;
    let folder = w.dir.path().join("backtests");
    w.engine.set_disk(Arc::new(Locks(folder.clone())));
    w.model.script("Implement T1: Title T1", vec![Step::Hold; 50]);
    let started = tokio::time::timeout(Duration::from_secs(10), w.engine.start_backtest(request(true))).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let made = replays(&w.engine);
    std::fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap(); // not a program
    let b = started.expect("it does not start replays again and again").unwrap();
    assert_eq!(made.len(), 1, "one replay");
    assert_eq!((b.state, b.items[0].state, made[0].state), (BacktestState::Halted, ItemState::Failed, RunState::Stopped), "{b:?}");
    assert!(b.reason.contains("cannot be saved"), "{}", b.reason);
}

/// A backtest whose replay is held, with the record on disk as a daemon that stopped between the two saves leaves it: the item still
/// queued. Returns the second daemon that reads it, and the ids.
async fn orphaned(w: &Wf) -> (Arc<Engine>, String, String) {
    w.model.script("Implement T1: Title T1", vec![Step::Hold, say(REPORT)]);
    w.model.script("Review T1: Title T1", vec![pass()]);
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    let replay = b.items[0].replay.clone().unwrap();
    // Asked, not only started: the held step is taken by this worker, not by the one that continues.
    w.until_asked(&replay, "Implement T1: Title T1", 2, 1).await;
    let file = w.dir.path().join(format!("backtests/{}.json", b.id));
    let mut record: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    record["items"][0]["state"] = json!("queued");
    record["items"][0]["replay"] = Value::Null;
    let text = serde_json::to_vec(&record).unwrap();
    std::fs::write(&file, &text).unwrap();
    let second = super::restart::restarted(w);
    second.set_pin_key(PIN_KEY.to_vec());
    second.set_disk(Arc::new(Free(std::sync::Mutex::new(Some(500 * GIB)))));
    // The old daemon is gone: its run and its worker are stopped here.
    w.engine.stop_backtest(&b.id).await.unwrap();
    until(10, "the old worker is cancelled", || w.running_workers(&replay) == 0).await;
    (second, b.id, replay)
}

#[tokio::test]
async fn a_replay_that_was_started_and_not_written_down_is_taken_not_started_again() {
    let (w, _) = set_of(&["one"]).await;
    let (second, id, replay) = orphaned(&w).await;
    second.continue_backtest(&id).await.unwrap();
    until_said(10, || format!("{:?}", second.backtest(&id)), || second.backtest(&id).is_some_and(|b| b.state == BacktestState::Done)).await;
    assert_eq!(replays(&second).len(), 1, "one replay for the item");
    assert_eq!(second.backtest(&id).unwrap().items[0].replay.as_deref(), Some(replay.as_str()));
}

#[tokio::test]
async fn stop_stops_the_replay_that_was_not_written_down() {
    let (w, _) = set_of(&["one"]).await;
    let (second, id, replay) = orphaned(&w).await;
    let stopped = second.stop_backtest(&id).await.unwrap();
    assert_eq!((stopped.items[0].state, stopped.items[0].replay.as_deref()), (ItemState::Stopped, Some(replay.as_str())), "{stopped:?}");
    assert_eq!(second.get(&replay).unwrap().state, RunState::Stopped);
}

/// Holds `git worktree add` of the next replay: `.git/info/attributes` is a pipe, so every git that reads it waits for a writer. This
/// thread answers at once, but for the git that fills a new worktree, which waits for `release`.
fn hold_worktree_add(project: &Path, source: String, adding: Arc<AtomicBool>, release: Arc<AtomicBool>) {
    let pipe = project.join(".git/info/attributes");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let trees = project.join(".kagent/worktrees");
    std::thread::spawn(move || loop {
        // Opening a pipe to write fails while nobody reads it.
        match std::fs::OpenOptions::new().write(true).custom_flags(O_NONBLOCK).open(&pipe) {
            Ok(writer) => {
                let new = std::fs::read_dir(&trees).into_iter().flatten().flatten().any(|e| !e.file_name().to_string_lossy().contains(&source));
                if new && !release.load(Ordering::SeqCst) {
                    adding.store(true, Ordering::SeqCst);
                    while !release.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
                drop(writer);
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => return,
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_a_slow_worktree_add_leaves_no_worktree() {
    let w = repo().await;
    let source = super::evalset::finished(&w, "one").await;
    w.engine.create_set("s", std::slice::from_ref(&source), "").unwrap();
    disk(&w, 500);
    let (adding, release) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    hold_worktree_add(&w.project, source.clone(), adding.clone(), release.clone());
    w.model.script("Implement T1: Title T1", vec![Step::Hold]);
    let b = w.engine.start_backtest(request(true)).await.unwrap();
    let replay = b.items[0].replay.clone().unwrap();
    until(10, "git fills the worktree", || adding.load(Ordering::SeqCst)).await;
    let (engine, id) = (w.engine.clone(), b.id.clone());
    let stop = tokio::spawn(async move { engine.stop_backtest(&id).await });
    // Longer than a stop used to wait for the driver.
    tokio::time::sleep(Duration::from_secs(12)).await;
    release.store(true, Ordering::SeqCst);
    let stopped = stop.await.unwrap().unwrap();
    until(10, "the driver left", || w.run(&replay).tasks[0].worktree.is_some()).await;
    let listed = git(&w.project, &["worktree", "list", "--porcelain"]);
    assert!(!listed.lines().any(|l| l.starts_with("worktree ") && l.contains(&replay)), "{listed}\n{stopped:?}");
    assert!(stopped.items[0].kept.is_empty(), "{stopped:?}");
}
