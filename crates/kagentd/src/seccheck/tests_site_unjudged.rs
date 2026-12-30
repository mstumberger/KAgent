//! A site check that could not look never reads clean (security-checks.md sections 17.4 and 17.5): redirects to another host,
//! challenges, refusals and a port 80 that hangs.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::checks::{Outcome, PUBLIC_FILES};
use super::site_files::FILES;
use super::tests_site_checks::{headers, titles, to_https, with, GOOD};
use super::tests_site_rig::{ports, reply, Answer, Got, Reply};
use super::tests_site_runs::{lab, Lab};

fn moved(path: &str) -> Reply {
    reply(301, &[&format!("location: https://www.shop.example{path}")], b"")
}

fn challenge() -> Reply {
    reply(403, &["cf-mitigated: challenge"], b"")
}

fn row(g: &Got) -> Option<usize> {
    FILES.iter().position(|f| f.path == g.path)
}

/// A site whose `/.env` is public in step 0 and that answers by the step after that.
async fn staged(after: impl Fn(usize, &Got) -> Reply + Send + Sync + 'static) -> (Lab, Arc<AtomicUsize>) {
    let step = Arc::new(AtomicUsize::new(0));
    let now = step.clone();
    let lab = lab(Arc::new(move |g| match now.load(Ordering::SeqCst) {
        0 if g.path == "/.env" => reply(200, &[], b"DB_HOST=1\n"),
        0 => reply(404, &[], b""),
        n => after(n, g),
    }))
    .await;
    (lab, step)
}

fn open_env(lab: &Lab, target: &str) -> bool {
    let open = lab.sec.store.findings(Some(target), Some("open"), lab.sec.now()).unwrap();
    open.iter().any(|f| f.place.ends_with("/.env"))
}

#[tokio::test]
async fn apex_redirect_is_not_clean() {
    let _ports = ports().await;
    let (lab, step) = staged(|_, g| moved(&g.path)).await;
    let target = lab.proven().await;
    assert_eq!(lab.run(&target, PUBLIC_FILES).await, Outcome::Ran);
    assert!(open_env(&lab, &target.id));
    step.store(1, Ordering::SeqCst);
    let outcome = lab.run(&target, PUBLIC_FILES).await;
    assert_eq!(outcome, Outcome::Failed("the site redirects to www.shop.example: register that name as a target".into()));
    assert!(open_env(&lab, &target.id), "an older finding stays open");
    assert!(lab.sec.store.assets(Some(&target.id)).unwrap().iter().any(|a| a.value == "www.shop.example" && !a.in_scope));
}

/// The random path alone is enough, and so is more than half of the rows; a few rows leave the run `ran`, and their findings open.
#[tokio::test]
async fn a_redirected_random_path_or_most_rows_fail_and_a_few_keep_their_findings() {
    let _ports = ports().await;
    let (lab, step) = staged(|step, g| match step {
        1 if g.path.starts_with("/kagent-check-") => moved(&g.path),
        2 if row(g).is_some_and(|i| i < 12) => moved(&g.path),
        3 if row(g).is_some_and(|i| i < 11) => moved(&g.path),
        // The same host is an answer like any other.
        4 => reply(301, &["location: https://shop.example/login"], b""),
        _ => reply(404, &[], b""),
    })
    .await;
    let target = lab.proven().await;
    assert_eq!(lab.run(&target, PUBLIC_FILES).await, Outcome::Ran);
    for failing in [1, 2] {
        step.store(failing, Ordering::SeqCst);
        let outcome = lab.run(&target, PUBLIC_FILES).await;
        assert!(matches!(&outcome, Outcome::Failed(w) if w.starts_with("the site redirects to www.shop.example")), "{failing}: {outcome:?}");
        assert!(open_env(&lab, &target.id));
    }
    step.store(3, Ordering::SeqCst);
    assert_eq!(lab.run(&target, PUBLIC_FILES).await, Outcome::Ran);
    assert!(open_env(&lab, &target.id), "a row that was not judged fixes nothing");
    step.store(4, Ordering::SeqCst);
    assert_eq!(lab.run(&target, PUBLIC_FILES).await, Outcome::Ran);
    assert!(!open_env(&lab, &target.id));
}

#[tokio::test]
async fn challenge_is_not_judged() {
    let _ports = ports().await;
    let (lab, step) = staged(|step, g| match step {
        1 if g.path == "/.env" => challenge(),
        2 if row(g).is_some_and(|i| i < 13) => challenge(),
        3 if g.path == "/.env" => reply(403, &[], b""),
        _ => reply(404, &[], b""),
    })
    .await;
    let target = lab.proven().await;
    assert_eq!(lab.run(&target, PUBLIC_FILES).await, Outcome::Ran);
    step.store(1, Ordering::SeqCst);
    assert_eq!(lab.run(&target, PUBLIC_FILES).await, Outcome::Ran);
    assert!(open_env(&lab, &target.id), "a challenge says nothing about the file");
    step.store(2, Ordering::SeqCst);
    let outcome = lab.run(&target, PUBLIC_FILES).await;
    assert!(matches!(&outcome, Outcome::Failed(w) if w.starts_with("13 paths were not judged")), "{outcome:?}");
    assert!(open_env(&lab, &target.id));
    // A plain 403 is "not public".
    step.store(3, Ordering::SeqCst);
    assert_eq!(lab.run(&target, PUBLIC_FILES).await, Outcome::Ran);
    assert!(!open_env(&lab, &target.id));
}

/// `/` with and without the foreign origin, each answered by its own function.
fn front(first: fn() -> Reply, foreign: fn() -> Reply) -> Answer {
    Arc::new(move |g| if g.head.to_ascii_lowercase().contains("\r\norigin: ") { foreign() } else { first() })
}

fn good() -> Reply {
    reply(200, GOOD, b"")
}

#[tokio::test]
async fn blocked_front_page() {
    let _ports = ports().await;
    for blocked in [|| reply(403, &[], b""), || reply(429, &[], b""), || reply(503, &[], b""), challenge as fn() -> Reply] {
        let (r, requests) = headers(front(blocked, good), Some(to_https())).await;
        assert!(matches!(&r.outcome, Outcome::Failed(w) if w.contains("/ answered") && w.contains("not judged")), "{:?}", r.outcome);
        assert_eq!((titles(&r), requests), (vec![], 3));
    }
}

#[tokio::test]
async fn foreign_origin_429() {
    let _ports = ports().await;
    let refused = || reply(429, &["access-control-allow-origin: https://kagent-check.invalid"], b"");
    let (r, _) = headers(front(good, refused), Some(to_https())).await;
    assert!(matches!(&r.outcome, Outcome::Failed(w) if w.contains("foreign Origin") && w.contains("429")), "{:?}", r.outcome);
    assert_eq!(titles(&r), []);
}

#[tokio::test]
async fn a_port_80_that_is_refused_or_challenged_is_not_judged() {
    let _ports = ports().await;
    let refused: Answer = Arc::new(|_| reply(403, &[], b""));
    let challenged: Answer = Arc::new(|_| challenge());
    for answer in [refused, challenged] {
        let (r, _) = headers(with(GOOD), Some(answer)).await;
        assert!(matches!(&r.outcome, Outcome::Failed(w) if w.contains("port 80")), "{:?}", r.outcome);
        assert_eq!(titles(&r), []);
    }
}

#[tokio::test]
async fn port80_timeout_fails() {
    let _ports = ports().await;
    let slow: Answer = Arc::new(|_| Reply { after: Duration::from_secs(20), ..reply(200, &[], b"") });
    let (r, _) = headers(with(GOOD), Some(slow)).await;
    assert!(matches!(&r.outcome, Outcome::Failed(w) if w.contains("port 80")), "{:?}", r.outcome);
}

/// A site that starts to answer every path with what one row takes for its file says nothing about that path.
#[tokio::test]
async fn a_path_answered_like_any_path_is_not_clean() {
    let _ports = ports().await;
    let (lab, step) = staged(|_, _| reply(200, &[], b"DB_HOST=1\n")).await;
    let target = lab.proven().await;
    assert_eq!(lab.run(&target, PUBLIC_FILES).await, Outcome::Ran);
    assert!(open_env(&lab, &target.id));
    step.store(1, Ordering::SeqCst);
    assert_eq!(lab.run(&target, PUBLIC_FILES).await, Outcome::Ran);
    assert!(open_env(&lab, &target.id), "the row was not judged, so the finding stays");
    let note = lab.sec.store.last_note(&target.id, PUBLIC_FILES).unwrap().unwrap_or_default();
    assert!(note.ends_with(", 1 not judged"), "{note}");
}
