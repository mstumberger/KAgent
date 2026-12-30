//! A code check always ends (security-checks.md section 16.1): many hits on one line, Stop in the middle of a scan, in the files and in
//! the history.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::checks::Outcome;
use super::code::STOPPED;
use super::code_files::unpinned_image;
use super::code_findings::{Sightings, TOO_MANY};
use super::test_rig::rig;
use super::tests_code_runs::{git, planted, put};
use super::tests_runs::run;

const LINE: usize = 1024 * 1024;

/// One line of at most 1 MiB, of `one(n)` for n from 0 on.
fn filled(one: impl Fn(usize) -> String) -> String {
    let mut out = String::with_capacity(LINE);
    for n in 0.. {
        let next = one(n);
        if out.len() + next.len() > LINE {
            break;
        }
        out.push_str(&next);
    }
    out
}

fn key(n: usize) -> String {
    format!("{}{}{n:028}", "gh", "p_Zk")
}

fn commit(dir: &Path) {
    git(dir, "commit", &["-q", "-m", "c"]);
}

#[test]
fn a_scan_looks_at_its_stop_flag_and_at_the_count_at_every_hit() {
    let text = filled(|n| format!("{} ", key(n)));
    let add = |stop: bool| {
        let mut seen = Sightings::default();
        let ended = seen.add(b"k", b"a.txt", &text, 1, false, &AtomicBool::new(stop)).err();
        (ended, seen.all.len())
    };
    assert_eq!(add(true), (Some(STOPPED), 0));
    assert_eq!(add(false), (Some(TOO_MANY), super::checks::FINDINGS_MAX + 1));
}

#[test]
fn a_dockerfile_of_many_stages_is_read_in_time() {
    let begun = Instant::now();
    assert_eq!(unpinned_image("Dockerfile", &filled(|n| format!("FROM a:1 AS s{n}\n"))), None);
    assert!(begun.elapsed() < Duration::from_secs(10), "{:?}", begun.elapsed());
}

#[tokio::test]
async fn many_hits_on_one_line() {
    let distinct = filled(|n| format!("{} ", key(n)));
    // Every hit lies in one word that is as long as the line.
    let joined = filled(|n| format!("AKIA{n:016}-"));
    let same = filled(|_| format!("AKIA{:016}-", 7));
    for (what, text, too_many) in [("distinct", distinct, true), ("one word", joined, true), ("the same", same, false)] {
        let r = rig();
        let t = planted(&r, "work", &[("a.txt", &text)]);
        commit(Path::new(&t.value));
        r.sec.limit_ms.store(25_000, Ordering::SeqCst);
        for check in ["secrets", "secrets-history"] {
            let begun = Instant::now();
            let outcome = run(&r, &t.id, check).await.unwrap();
            match too_many {
                true => assert!(matches!(&outcome, Outcome::Failed(why) if why.starts_with("too many findings")), "{what}, {check}: {outcome:?}"),
                false => assert_eq!(outcome, Outcome::Ran, "{what}, {check}"),
            }
            assert!(begun.elapsed() < Duration::from_secs(25), "{what}, {check}: {:?}", begun.elapsed());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_during_a_scan() {
    let r = rig();
    let t = planted(&r, "work", &[]);
    let dir = Path::new(&t.value);
    // Under the limit of findings: 900 values and 29,000 places on one line, then more to read.
    put(dir, "a.txt", &filled(|n| format!("{} ", key(n % 900))));
    for i in 0..40 {
        put(dir, &format!("b{i}.txt"), &filled(|n| if n % 2 == 0 { format!("{} ", key(1)) } else { format!("{i} word ") }));
    }
    commit(dir);
    for check in ["secrets", "secrets-history"] {
        let started = r.sec.start(&t.id, check, "owner").await.unwrap();
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(r.sec.is_running(&t.id), "{check}: it still scans");
        let stopped = Instant::now();
        r.sec.stop(&started.run_id).unwrap();
        assert_eq!(started.done.await.unwrap().outcome, Outcome::Skipped("stopped".into()), "{check}");
        assert!(stopped.elapsed() < Duration::from_secs(3), "{check}: {:?}", stopped.elapsed());
        assert!(!r.sec.is_running(&t.id), "{check}: the slot is free");
    }
}
