//! The owner's routes of the watches (pr-readiness.md section 8), through the functions the handlers call: the checks of section 4 in
//! their order, the number or the link, the count, Check now and Stop. The route walk (`route_walk_tests.rs`) proves the four routes are
//! owner routes. The `gh` answers are from documentation, not recorded.

use axum::http::StatusCode;
use kagent_core::workflow::push::Facts;
use kagent_core::workflow::push_step::{PushEntry, PushState};
use kagent_core::workflow::{Run, RunState};
use serde_json::json;

use super::gh::Repo;
use super::harness_tests::{H, SHA};
use super::http::{check, new_watch, pr_number, start, stop};
use crate::server::HttpError;

fn entry(task: &str, state: PushState, host: &str, path: &str, branch: &str) -> PushEntry {
    let facts = Facts { remote: "origin".into(), host: host.into(), path: path.into(), branch: branch.into(), sha: SHA.into(), previous: None, commits: vec![], commit_count: 1, files: 1, url_hash: "h".into() };
    PushEntry { task: task.into(), n: 1, state, facts: Some(facts), fingerprint: "f".repeat(64), reason: String::new(), pushed: Some(SHA.into()), pushed_at: None, pull_request: None, failed_at: None, address_note: String::new() }
}

fn good(task: &str) -> PushEntry {
    entry(task, PushState::Pushed, "github.com", "/owner/repo.git", "kagent/run_x/t1")
}

fn run_with(pushes: Vec<PushEntry>) -> Run {
    let mut run = crate::runs::tests::sample("/p", RunState::Done, vec![]);
    run.id = "run_x".into();
    run.pushes = pushes;
    run
}

fn refused<T: std::fmt::Debug>(r: Result<T, HttpError>) -> (StatusCode, String) {
    let HttpError(s, _, m) = r.unwrap_err();
    (s, m)
}

#[test]
fn start_needs_the_setting_a_pushed_task_and_github_com() {
    let h = H::new();
    let body = json!({"pr": "12"});
    let run = || Some(run_with(vec![good("T1")]));
    h.set_enabled(false);
    let (s, m) = refused(start(&h.r, run(), "run_x", "T1", &body));
    assert!(s == StatusCode::CONFLICT && m.contains("is off"), "{s} {m}");
    h.set_enabled(true);
    assert_eq!(refused(start(&h.r, None, "run_x", "T1", &body)).0, StatusCode::NOT_FOUND, "no such run");
    assert_eq!(refused(start(&h.r, run(), "run_x", "T9", &body)).0, StatusCode::NOT_FOUND, "no push of that task");
    let bad = |e: PushEntry, why: &str| {
        let (s, m) = refused(start(&h.r, Some(run_with(vec![e])), "run_x", "T1", &body));
        assert!(s == StatusCode::CONFLICT && m.contains(why), "{why}: {s} {m}");
    };
    bad(entry("T1", PushState::Asking, "github.com", "/owner/repo.git", "kagent/run_x/t1"), "push it first");
    bad(entry("T1", PushState::Pushed, "gitlab.com", "/owner/repo.git", "kagent/run_x/t1"), "github.com");
    bad(entry("T1", PushState::Pushed, "github.com.evil.example", "/owner/repo.git", "kagent/run_x/t1"), "github.com");
    bad(entry("T1", PushState::Pushed, "github.com", "/owner/repo/extra.git", "kagent/run_x/t1"), "cannot be watched");
    bad(entry("T1", PushState::Pushed, "github.com", "/owner/repo.git", "kagent/run x"), "branch name");
    bad(entry("T1", PushState::Pushed, "github.com", "/owner/repo.git", "--upload-pack=x"), "branch name");
    let mut nofacts = good("T1");
    nofacts.facts = None;
    bad(nofacts, "no facts");
    let (s, m) = refused(start(&h.r, run(), "run_x", "T1", &json!({"pr": "12", "extra": 1})));
    assert!(s == StatusCode::BAD_REQUEST && m.contains("expected {pr"), "{s} {m}");
    let w = start(&h.r, run(), "run_x", "T1", &body).unwrap();
    assert_eq!((w.repo.shown().as_str(), w.number.get(), w.branch.as_str(), w.pushed.as_deref()), ("owner/repo", 12, "kagent/run_x/t1", Some(SHA)));
    assert_eq!(w.link(), "https://github.com/owner/repo/pull/12", "the link is built from validated parts");
}

#[test]
fn the_number_or_exactly_the_link_of_that_repository() {
    let repo = Repo::parse("Owner/Repo").unwrap();
    let n = |s: &str| pr_number(s, &repo).map(|n| n.get());
    assert_eq!(n("12"), Ok(12));
    assert_eq!(n("https://github.com/owner/repo/pull/12"), Ok(12), "case of owner and name is not compared");
    assert_eq!(n("https://github.com/OWNER/REPO/pull/7"), Ok(7));
    for bad in [
        "012",
        "0",
        "12 ",
        " 12",
        "",
        "1000000000",
        "-1",
        "1e3",
        "https://github.com/other/repo/pull/12",
        "https://github.com/owner/other/pull/12",
        "http://github.com/owner/repo/pull/12",
        "https://github.com/owner/repo/pull/12?x=1",
        "https://github.com/owner/repo/pull/12#c",
        "https://github.com/owner/repo/pull/12/files",
        "https://github.com/owner/repo/pull/12/",
        "https://github.com/owner/repo/pull/",
        "https://github.com/owner/repo/issues/12",
        "https://github.com.evil.example/owner/repo/pull/12",
        "https://evil.example/https://github.com/owner/repo/pull/12",
        "https://user@github.com/owner/repo/pull/12",
        "github.com/owner/repo/pull/12",
    ] {
        assert!(n(bad).is_err(), "{bad:?} is refused");
    }
}

#[test]
fn at_most_ten_and_one_per_task() {
    let h = H::new();
    let pushes: Vec<PushEntry> = (1..=12).map(|i| good(&format!("T{i}"))).collect();
    let run = || Some(run_with(pushes.clone()));
    let body = json!({"pr": "12"});
    for i in 1..=10 {
        start(&h.r, run(), "run_x", &format!("T{i}"), &body).unwrap();
    }
    let (s, m) = refused(start(&h.r, run(), "run_x", "T11", &body));
    assert!(s == StatusCode::CONFLICT && m.contains("10 pull requests"), "{s} {m}");
    let (s, m) = refused(start(&h.r, run(), "run_x", "T1", &body));
    assert!(s == StatusCode::CONFLICT && m.contains("watched already"), "{s} {m}");
    stop(&h.r, "run_x", "T1").unwrap();
    start(&h.r, run(), "run_x", "T11", &body).unwrap();
    start(&h.r, run(), "run_x", "T1", &body).expect_err("ten again");
    stop(&h.r, "run_x", "T2").unwrap();
    start(&h.r, run(), "run_x", "T1", &body).expect("an ended watch is replaced");
    assert_eq!(h.r.lines_for("run_x").len(), 11, "the replaced watch is one record, the stopped T2 stays as ended");
}

#[tokio::test]
async fn check_now_waits_60_s_and_the_cap() {
    let h = H::new();
    h.all_ok();
    assert_eq!(refused(check(&h.r, "run_x", "T1")).0, StatusCode::NOT_FOUND);
    start(&h.r, Some(run_with(vec![good("T1")])), "run_x", "T1", &json!({"pr": "12"})).unwrap();
    h.r.tick().await;
    let (s, m) = refused(check(&h.r, "run_x", "T1"));
    assert!(s == StatusCode::TOO_MANY_REQUESTS && m.contains("60 seconds"), "{s} {m}");
    h.advance(61);
    check(&h.r, "run_x", "T1").unwrap();
    for i in 0..120 {
        h.r.inner.lock().unwrap().pace.record(h.now() - chrono::Duration::seconds(i));
    }
    h.advance(61);
    h.r.tick().await;
    h.advance(61);
    let (s, m) = refused(check(&h.r, "run_x", "T1"));
    assert!(s == StatusCode::TOO_MANY_REQUESTS && m.contains("120 calls") && m.contains("free again at"), "{s} {m}");
    h.set_enabled(false);
    assert_eq!(refused(check(&h.r, "run_x", "T1")).0, StatusCode::CONFLICT, "off: no check");
}

#[test]
fn stop_ends_with_stopped_and_no_notice() {
    let mut h = H::new();
    start(&h.r, Some(run_with(vec![good("T1")])), "run_x", "T1", &json!({"pr": "12"})).unwrap();
    let w = stop(&h.r, "run_x", "T1").unwrap();
    assert_eq!(w.state, super::store::WatchState::Ended { code: "stopped".into() });
    assert!(h.notices().is_empty(), "the owner's own Stop is not told back to him");
    assert_eq!(refused(stop(&h.r, "run_x", "T1")).0, StatusCode::NOT_FOUND, "stopped already");
    let audit = h.audit_text();
    assert!(audit.contains("\"state\":\"watch\"") && audit.contains("\"state\":\"stop\"") && audit.contains("\"code\":\"stopped\""), "{audit}");
}

#[tokio::test]
async fn get_lists_the_gh_state_and_the_calls() {
    let h = H::new();
    h.view(include_str!("fixtures/view_ready.json"));
    h.checks(include_str!("fixtures/checks_hostile.json"));
    h.threads(include_str!("fixtures/threads_none.json"));
    let none = h.r.overview();
    assert_eq!((none["enabled"].clone(), none["ghStatus"]["state"].clone(), none["calls"]["used"].clone(), none["calls"]["cap"].clone()), (json!(true), json!("found"), json!(0), json!(120)));
    assert!(none["ghStatus"]["path"].as_str().unwrap().ends_with("/gh"));
    start(&h.r, Some(run_with(vec![good("T1")])), "run_x", "T1", &json!({"pr": "12"})).unwrap();
    h.r.tick().await;
    let v = h.r.overview();
    assert_eq!(v["calls"]["used"], json!(4), "the login, the pull request, its checks and its threads");
    let w = &v["watches"][0];
    assert_eq!((w["id"].clone(), w["link"].clone(), w["repoShown"].clone()), (json!("run_x/T1"), json!("https://github.com/owner/repo/pull/12"), json!("owner/repo")));
    assert_eq!(w["status"]["verdict"], json!("blocked"));
    let text = v.to_string();
    for raw in ['\u{1b}', '\u{202e}'] {
        assert!(!text.contains(raw), "hostile check names are cleaned: {raw:?}");
    }
    assert!(w["phrases"][0].as_str().unwrap().contains("required check"), "the page gets the fixed phrases");
    h.set_enabled(false);
    assert_eq!(h.r.overview()["enabled"], json!(false));
    // `new_watch` is the whole check of a start: a task of another run is not found in this one.
    assert_eq!(refused(new_watch(&run_with(vec![good("T1")]), "T2", &json!({"pr": "1"}))).0, StatusCode::NOT_FOUND);
}
