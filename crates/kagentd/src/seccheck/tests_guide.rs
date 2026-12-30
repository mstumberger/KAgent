//! The hardening guide (security-checks.md section 20.5): every check is in it, every covered point names a check, and no result says safe.

use serde_json::Value;

use super::checks::{self, CHECKS};
use super::guide::{BY_HAND, POINTS};
use super::test_rig::rig;
use super::tests_code_runs::{planted, put};
use super::tests_runs::run;

#[test]
fn every_covered_point_names_a_check_and_every_check_has_a_point() {
    for p in POINTS {
        assert!(p.covered_by == BY_HAND || checks::check(p.covered_by).is_some(), "{}: {}", p.id, p.covered_by);
        assert!(!p.point.is_empty() && !p.why.is_empty() && !p.how.is_empty(), "{}", p.id);
    }
    for c in &CHECKS {
        assert!(POINTS.iter().any(|p| p.covered_by == c.id), "no point names the check {}", c.id);
    }
    let mut ids: Vec<&str> = POINTS.iter().map(|p| p.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), POINTS.len());
}

#[test]
fn the_user_guide_lists_every_point() {
    let guide = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/GUIDE.md")).unwrap();
    for p in POINTS {
        assert!(guide.contains(p.point), "docs/GUIDE.md lacks: {}", p.point);
    }
}

fn said(guide: &Value, id: &str) -> Vec<String> {
    let point = guide["points"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap();
    point["results"].as_array().unwrap().iter().map(|r| r["said"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn a_covered_point_shows_the_last_result_of_each_target_and_never_safe() {
    let r = rig();
    let t = planted(&r, "work", &[("readme.txt", "hello\n")]);
    r.site("example.org");
    let before = r.sec.guide().unwrap();
    assert_eq!((said(&before, "secrets-now"), said(&before, "tls"), said(&before, "own")), (vec!["not run".to_string()], vec!["not run".to_string()], vec!["not proven".to_string()]));
    assert_eq!(said(&before, "second-factor"), Vec::<String>::new());
    run(&r, &t.id, "secrets").await.unwrap();
    run(&r, &t.id, "inventory").await.unwrap();
    let clean = r.sec.guide().unwrap();
    assert_eq!(said(&clean, "secrets-now"), ["last run found nothing, 2027-01-15"]);
    assert_eq!(said(&clean, "tracked"), ["last run listed the files, 2027-01-15"]);
    put(&r.home.join("work"), "config.py", &format!("GITHUB = \"{}\"\n", super::tests_code::token()));
    r.pass(1);
    run(&r, &t.id, "secrets").await.unwrap();
    assert_eq!(said(&r.sec.guide().unwrap(), "secrets-now"), ["last run found 1, 2027-01-15"]);
    std::fs::write(r.home.join("work/.git/index"), "broken").unwrap();
    r.pass(1);
    run(&r, &t.id, "secrets").await.unwrap();
    let failed = r.sec.guide().unwrap();
    assert_eq!(said(&failed, "secrets-now"), ["last run failed, 2027-01-15"]);
    let all: String = failed["points"].as_array().unwrap().iter().flat_map(|p| p["results"].as_array().unwrap().iter()).map(|r| r["said"].to_string()).collect();
    assert!(!all.contains("safe"));
}
