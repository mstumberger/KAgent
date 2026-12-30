//! The verdicts of `headers` follow what a browser does with the values (security-checks.md section 17.4).

use std::sync::Arc;

use super::checks::{Outcome, Report};
use super::tests_site_checks::{headers, titles, to_https, GOOD};
use super::tests_site_rig::{ports, reply, Answer};

const WEAK: &str = "The Content-Security-Policy allows unsafe-inline, unsafe-eval or any source";
const FRAMED: &str = "Other sites may show this page in a frame";

/// `GOOD` with `extra` in the place of its policy.
async fn judged(extra: &[&str]) -> Report {
    let mut all: Vec<String> = GOOD.iter().filter(|h| !h.starts_with("content-security-policy")).map(|h| h.to_string()).collect();
    all.extend(extra.iter().map(|h| h.to_string()));
    let answer: Answer = Arc::new(move |_| reply(200, &all.iter().map(String::as_str).collect::<Vec<_>>(), b""));
    let (r, _) = headers(answer, Some(to_https())).await;
    assert_eq!(r.outcome, Outcome::Ran);
    r
}

fn names(r: &Report) -> Vec<&'static str> {
    titles(r).into_iter().map(|t| t.1).collect()
}

fn long_policy(first: &str) -> String {
    format!("content-security-policy: {first}; img-src {}; frame-ancestors 'none'", "https://images.example ".repeat(200))
}

#[tokio::test]
async fn csp_with_nonce_and_late_frame_ancestors() {
    let _ports = ports().await;
    let policy = long_policy("default-src 'self'; script-src 'nonce-r4nd0m' 'strict-dynamic' 'unsafe-inline'");
    assert!(policy.len() > 4000);
    assert_eq!(names(&judged(&[&policy]).await), Vec::<&str>::new());
    // What is written down stays short.
    let r = judged(&[&long_policy("script-src 'unsafe-eval'")]).await;
    assert_eq!(names(&r), [WEAK]);
    assert!(r.found[0].evidence.len() < 320, "{}", r.found[0].evidence.len());
}

#[tokio::test]
async fn unsafe_inline_is_ignored_beside_a_nonce_or_a_hash() {
    let _ports = ports().await;
    for source in ["'nonce-abc'", "'sha256-abc='", "'sha384-abc='", "'sha512-abc='", "'strict-dynamic'"] {
        let policy = format!("content-security-policy: script-src 'unsafe-inline' {source}; frame-ancestors 'none'");
        assert_eq!(names(&judged(&[&policy]).await), Vec::<&str>::new(), "{source}");
    }
    // Only in the same directive, and only unsafe-inline.
    for policy in ["default-src 'unsafe-inline'; script-src 'nonce-abc'", "script-src 'nonce-abc' 'unsafe-eval'", "script-src 'nonce-abc' *"] {
        let policy = format!("content-security-policy: {policy}; frame-ancestors 'none'");
        assert_eq!(names(&judged(&[&policy]).await), [WEAK], "{policy}");
    }
}

#[tokio::test]
async fn what_protects_against_framing() {
    let _ports = ports().await;
    const PLAIN: &str = "content-security-policy: default-src 'self'";
    for value in ["DENY", "sameorigin"] {
        assert_eq!(names(&judged(&[PLAIN, &format!("x-frame-options: {value}")]).await), Vec::<&str>::new(), "{value}");
    }
    for value in ["ALLOW-FROM https://other.example", "ALLOWALL", ""] {
        assert_eq!(names(&judged(&[PLAIN, &format!("x-frame-options: {value}")]).await), [FRAMED], "{value}");
    }
    assert_eq!(names(&judged(&["content-security-policy: default-src 'self'; frame-ancestors *"]).await), [FRAMED]);
    // A browser that reads frame-ancestors does not read X-Frame-Options.
    assert_eq!(names(&judged(&["content-security-policy: frame-ancestors *", "x-frame-options: DENY"]).await), [FRAMED]);
    assert_eq!(names(&judged(&["content-security-policy: frame-ancestors 'self' https://shop.example"]).await), Vec::<&str>::new());
}

#[tokio::test]
async fn any_origin_with_credentials_is_low_and_said_to_be_refused() {
    let _ports = ports().await;
    const POLICY: &str = "content-security-policy: frame-ancestors 'none'";
    let r = judged(&[POLICY, "access-control-allow-origin: *", "access-control-allow-credentials: true"]).await;
    assert_eq!(titles(&r), [("low", "Any origin and the visitor's login are both allowed (browsers refuse this)")]);
    assert!(r.found[0].caveat.contains("Browsers refuse"), "{}", r.found[0].caveat);
}

#[tokio::test]
async fn a_missing_hsts_says_what_was_not_seen() {
    let _ports = ports().await;
    let (r, _) = headers(Arc::new(|_| reply(200, &[], b"")), Some(to_https())).await;
    let hsts = r.found.iter().find(|f| f.title.contains("HSTS")).unwrap();
    assert!(hsts.caveat.contains("includeSubDomains"), "{}", hsts.caveat);
}
