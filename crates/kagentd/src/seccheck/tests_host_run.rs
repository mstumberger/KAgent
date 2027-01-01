//! The periodic rounds and the look at this PC in them (security-checks.md section 19.7 H7): the real loop with a counted stand-in for
//! the other checks and a clock the test moves.

use std::process::Command;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::signs_rules::HOST_STUCK;
use super::tests_host_pass::{certificates, desk, file, Desk};
use crate::watch::sources::{rounds, Checks};

struct Counted(Arc<AtomicUsize>);

#[async_trait]
impl Checks for Counted {
    async fn round(&mut self, _now: Instant) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// The loop, with `seconds` as its clock: each look at the clock adds `step` to it first.
fn run(d: &Desk, seconds: Arc<AtomicU64>, step: u64) -> (Arc<AtomicUsize>, CancellationToken) {
    let (count, cancel) = (Arc::new(AtomicUsize::new(0)), CancellationToken::new());
    let start = Instant::now();
    let clock = move || start + Duration::from_secs(seconds.fetch_add(step, Ordering::SeqCst));
    tokio::spawn(rounds(Counted(count.clone()), d.pc.clone(), clock, || Duration::from_millis(1), cancel.clone()));
    (count, cancel)
}

async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("waited 5 s for: {what}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_loop_looks_at_this_pc_after_one_full_period() {
    let d = desk();
    let seconds = Arc::new(AtomicU64::new(0));
    let (count, cancel) = run(&d, seconds.clone(), 0);
    until("rounds", || count.load(Ordering::SeqCst) > 20).await;
    seconds.store(299, Ordering::SeqCst);
    let before = count.load(Ordering::SeqCst);
    until("more rounds", || count.load(Ordering::SeqCst) > before + 20).await;
    assert_eq!((d.r.sec.host_report(), d.pc.root().opened()), (None, 0), "not before 300 s");
    seconds.store(300, Ordering::SeqCst);
    until("the first look", || d.r.sec.host_report().is_some()).await;
    cancel.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_look_that_hangs_holds_no_other_check_and_is_said_once() {
    let d = desk();
    // A name that no one writes: the read of it waits, as one of a dead mount does.
    let folder = d.fake.proc().join("7");
    std::fs::create_dir_all(&folder).unwrap();
    let pipe = folder.join("comm");
    assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let (count, cancel) = run(&d, Arc::new(AtomicU64::new(0)), 30);
    // 100 rounds of 30 s: ten periods of the look.
    until("the other checks go on", || count.load(Ordering::SeqCst) > 100).await;
    let stuck: Vec<_> = d.raised().into_iter().filter(|a| a.rule == HOST_STUCK).collect();
    assert_eq!((stuck.len(), stuck[0].count, stuck[0].proposal.as_str()), (1, 1, ""));
    assert!(d.r.sec.host_stuck() && d.r.sec.host_report().is_none());
    // The mount answers again: the held look ends, and the next one is a normal one.
    let held = folder.join("held");
    std::fs::rename(&pipe, &held).unwrap();
    let one = file(&d.fake, "ca.pem", &certificates(1));
    d.fake.process(7, "node", &[("SSL_CERT_FILE", &one)]);
    drop(std::fs::OpenOptions::new().write(true).open(&held).unwrap());
    until("a look that finishes", || d.r.sec.host_report().is_some_and(|r| r.found == 1) && !d.r.sec.host_stuck()).await;
    assert_eq!(d.raised().iter().filter(|a| a.rule == HOST_STUCK).count(), 1);
    cancel.cancel();
}
