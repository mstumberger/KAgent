//! The rules of the attack signs and their timelines (security-checks.md sections 19.4 and 19.6). Every event is built here.

use std::collections::HashSet;
use std::net::IpAddr;

use super::settings::{Kind, Target};
use super::signs_alert::{hit, INSIDE};
use super::signs_event::{Login, LoginEvent, Method, PathClass, WebEvent};
use super::signs_judge::Sign;
use super::signs_rules::*;
use super::signs_window::{Window, COOLDOWN_SECS, EVENTS_MAX, KEEP_SECS, SOURCES_MAX};
use crate::watch::Severity;

const T: u64 = 1_800_000_000;
const NOW: i64 = 1_800_000_000;

fn ip(n: u8) -> IpAddr {
    IpAddr::from([203, 0, 113, n])
}

fn web(at: u64, source: IpAddr, method: Method, status: u16, class: PathClass) -> WebEvent {
    WebEvent { at: T + at, source, method, status, bytes: 100, class }
}

fn login(at: u64, source: IpAddr, outcome: Login, account: u64) -> LoginEvent {
    LoginEvent { at: T + at, source, outcome, account }
}

fn judged(logins: Vec<LoginEvent>, web: Vec<WebEvent>) -> Vec<Sign> {
    let mut window = Window::default();
    window.add(logins, web);
    window.judge(false, &|_| false, NOW)
}

fn rules(logins: Vec<LoginEvent>, web: Vec<WebEvent>) -> Vec<&'static str> {
    judged(logins, web).into_iter().map(|s| s.rule).collect()
}

/// `n` missing paths, `step` seconds apart.
fn missing(n: u64, step: u64, source: impl Fn(u64) -> IpAddr) -> Vec<WebEvent> {
    (0..n).map(|i| web(i * step, source(i), Method::Get, 404, PathClass::Other)).collect()
}

#[test]
fn probe_burst_and_its_timelines() {
    assert_eq!(rules(vec![], missing(30, 10, |_| ip(1))), [PROBE_BURST]);
    // Sensitive paths count with any answer.
    assert_eq!(rules(vec![], (0..30).map(|i| web(i, ip(1), Method::Get, 200, PathClass::Sensitive)).collect()), [PROBE_BURST]);
    assert!(rules(vec![], missing(29, 1, |_| ip(1))).is_empty(), "one under");
    assert!(rules(vec![], missing(30, 11, |_| ip(1))).is_empty(), "the same count, over 5 minutes");
    assert!(rules(vec![], missing(30, 1, |i| ip((i % 2) as u8))).is_empty(), "split over two sources");
}

/// `n` failed logins of one source, each for an account of its own.
fn sprayed(n: u64, step: u64, source: impl Fn(u64) -> IpAddr) -> Vec<LoginEvent> {
    (0..n).map(|i| login(i * step, source(i), Login::Failed, 100 + i)).collect()
}

#[test]
fn login_spray_by_accounts_and_by_addresses() {
    assert_eq!(rules(sprayed(8, 60, |_| ip(1)), vec![]), [LOGIN_SPRAY]);
    assert!(rules(sprayed(7, 1, |_| ip(1)), vec![]).is_empty(), "one under");
    assert!(rules(sprayed(8, 90, |_| ip(1)), vec![]).is_empty(), "over 10 minutes");
    assert!(rules(sprayed(8, 1, |i| ip((i % 2) as u8)), vec![]).is_empty(), "split");
    assert!(rules((0..50).map(|i| login(i, ip(1), Login::Failed, 1)).collect(), vec![]).is_empty(), "one account many times is no spray");
    let spread = |n: u8| (0..n).map(|i| login(u64::from(i), ip(i), Login::Failed, 7)).collect::<Vec<_>>();
    let found = judged(spread(8), vec![]);
    assert_eq!((found.len(), found[0].rule, found[0].source, found[0].count, found[0].sources.len()), (1, LOGIN_SPRAY, None, 8, 8));
    assert!(rules(spread(7), vec![]).is_empty());
}

fn guessed(failures: u64, step: u64, source: impl Fn(u64) -> IpAddr, success: bool) -> Vec<LoginEvent> {
    let mut out: Vec<LoginEvent> = (0..failures).map(|i| login(i * step, source(i), Login::Failed, 1)).collect();
    if success {
        out.push(login(failures * step, ip(1), Login::Accepted, 1));
    }
    out
}

#[test]
fn a_login_after_failures_and_its_timelines() {
    assert_eq!(rules(guessed(10, 10, |_| ip(1), true), vec![]), [LOGIN_AFTER]);
    assert!(rules(guessed(9, 10, |_| ip(1), true), vec![]).is_empty(), "one under");
    assert!(rules(guessed(10, 70, |_| ip(1), true), vec![]).is_empty(), "the first ones are older than 10 minutes");
    assert!(rules(guessed(10, 10, |i| ip((i % 2) as u8), true), vec![]).is_empty(), "split");
    assert!(rules(guessed(10, 10, |_| ip(1), false), vec![]).is_empty(), "no success");
    // An account the server does not have writes two lines for one try.
    let twice = (0..9).flat_map(|i| [login(i, ip(1), Login::Invalid, 1), login(i, ip(1), Login::Failed, 1)]).chain([login(20, ip(1), Login::Accepted, 2)]);
    assert!(rules(twice.collect(), vec![]).is_empty());
}

fn walk(n: u64, step: u64, numbers: u64, refused: u64, source: impl Fn(u64) -> IpAddr) -> Vec<WebEvent> {
    (0..n).map(|i| web(i * step, source(i), Method::Get, if i < refused { 403 } else { 200 }, PathClass::Numbered { number: 1000 + i * numbers, under: 5 })).collect()
}

#[test]
fn an_object_walk_and_its_timelines() {
    let found = judged(vec![], walk(20, 10, 1, 11, |_| ip(1)));
    assert_eq!((found[0].rule, found[0].count, found[0].other, found.len()), (OBJECT_WALK, 20, 11, 1));
    assert!(rules(vec![], walk(19, 1, 1, 19, |_| ip(1))).is_empty(), "one under");
    assert!(rules(vec![], walk(20, 17, 1, 20, |_| ip(1))).is_empty(), "over 5 minutes");
    assert!(rules(vec![], walk(20, 1, 1, 20, |i| ip((i % 2) as u8))).is_empty(), "split");
    assert!(rules(vec![], walk(20, 1, 1, 10, |_| ip(1))).is_empty(), "half answered is not more than half refused");
    assert!(rules(vec![], walk(20, 1, 20, 20, |_| ip(1))).is_empty(), "numbers far apart");
    let two_paths = walk(20, 1, 1, 20, |_| ip(1)).into_iter().enumerate().map(|(i, mut e)| {
        e.class = PathClass::Numbered { number: 1000 + i as u64, under: (i % 2) as u64 };
        e
    });
    assert!(rules(vec![], two_paths.collect()).is_empty(), "two paths");
    assert!(rules(vec![], (0..30).map(|i| web(i, ip(1), Method::Get, 403, PathClass::Numbered { number: 7, under: 5 })).collect::<Vec<_>>()).iter().all(|r| *r != OBJECT_WALK), "one record again and again");
}

/// Looks, listings, probes and login posts, `of` each.
fn stages(of: [u64; 4], step: u64, source: impl Fn(u64) -> IpAddr) -> Vec<WebEvent> {
    let kinds = [(Method::Get, 200, PathClass::Other), (Method::Get, 200, PathClass::Listing), (Method::Get, 403, PathClass::Sensitive), (Method::Post, 401, PathClass::Login)];
    let deeds = kinds.iter().zip(of).flat_map(|(kind, n)| (0..n).map(move |_| *kind));
    deeds.enumerate().map(|(i, (method, status, class))| web(i as u64 * step, source(i as u64), method, status, class)).collect()
}

#[test]
fn several_stages_and_their_timelines() {
    assert_eq!(rules(vec![], stages([5, 3, 5, 0], 1, |_| ip(1))), [MULTI_STAGE]);
    assert_eq!(rules(vec![], stages([5, 0, 5, 3], 1, |_| ip(1))), [MULTI_STAGE]);
    let with_ssh = (0..3).map(|i| login(i, ip(1), Login::Failed, 1)).collect();
    assert_eq!(rules(with_ssh, stages([5, 0, 5, 0], 1, |_| ip(1))), [MULTI_STAGE]);
    let without_probing = (0..3).map(|i| login(i, ip(1), Login::Failed, 1)).collect();
    assert!(rules(without_probing, stages([5, 3, 0, 0], 1, |_| ip(1))).is_empty(), "probing is needed");
    assert!(rules(vec![], stages([4, 3, 5, 0], 1, |_| ip(1))).is_empty(), "one under");
    assert!(rules(vec![], stages([5, 3, 0, 0], 1, |_| ip(1))).is_empty(), "two stages only");
    assert!(rules(vec![], stages([5, 3, 5, 0], 60, |_| ip(1))).is_empty(), "over 10 minutes");
    assert!(rules(vec![], stages([5, 3, 5, 0], 1, |i| ip((i % 2) as u8))).is_empty(), "split");
}

fn refused_then_on(refusals: u64, then: u64, step: u64, source: impl Fn(u64) -> IpAddr) -> Vec<WebEvent> {
    (0..refusals + then).map(|i| web(i * step, source(i), Method::Get, if i < refusals { 429 } else { 200 }, PathClass::Other)).collect()
}

#[test]
fn going_on_after_refusals_and_its_timelines() {
    let found = judged(vec![], refused_then_on(20, 20, 5, |_| ip(1)));
    assert_eq!((found[0].rule, found[0].count, found[0].other), (PERSISTS, 20, 20));
    assert!(rules(vec![], refused_then_on(20, 19, 1, |_| ip(1))).is_empty(), "one under");
    assert!(rules(vec![], refused_then_on(19, 40, 1, |_| ip(1))).is_empty(), "one refusal under");
    assert!(rules(vec![], refused_then_on(20, 20, 16, |_| ip(1))).is_empty(), "over 10 minutes");
    assert!(rules(vec![], refused_then_on(20, 20, 1, |i| ip((i % 2) as u8))).is_empty(), "split");
    assert!(rules(vec![], refused_then_on(20, 0, 1, |_| ip(1))).is_empty(), "refused and stopped");
}

/// A sign is raised when a new event is part of it, once an hour, also when it spans two passes.
#[test]
fn a_window_over_two_passes_raises_once() {
    let mut window = Window::default();
    let all = missing(40, 5, |_| ip(1));
    window.add(vec![], all[..20].to_vec());
    assert!(window.judge(false, &|_| false, NOW).is_empty());
    window.add(vec![], all[20..30].to_vec());
    assert_eq!(window.judge(false, &|_| false, NOW + 300).len(), 1);
    window.add(vec![], all[30..].to_vec());
    assert!(window.judge(false, &|_| false, NOW + 600).is_empty(), "within the hour");
    assert!(window.judge(false, &|_| false, NOW + 600 + COOLDOWN_SECS).is_empty(), "old events raise nothing, ever");
    window.add(vec![], missing(30, 1, |_| ip(1)).into_iter().map(|mut e| {
        e.at += 4000;
        e
    }));
    assert_eq!(window.judge(false, &|_| false, NOW + 600 + COOLDOWN_SECS).len(), 1);
}

#[test]
fn a_trusted_source_never_alerts_and_behind_a_proxy_no_web_rule_does() {
    let trusted = |a: IpAddr| a == ip(1);
    let mut window = Window::default();
    window.add(sprayed(8, 1, |_| ip(1)), missing(30, 1, |_| ip(1)));
    assert!(window.judge(false, &trusted, NOW).is_empty());
    // Trusted addresses do not count towards one account failing from many either.
    let mut window = Window::default();
    window.add((0..8).map(|i| login(u64::from(i), ip(i), Login::Failed, 7)).collect::<Vec<_>>(), vec![]);
    assert!(window.judge(false, &trusted, NOW).is_empty());
    let mut window = Window::default();
    window.add(sprayed(8, 1, |_| ip(2)), missing(30, 1, |_| ip(2)));
    let found: Vec<&str> = window.judge(true, &|_| false, NOW).iter().map(|s| s.rule).collect();
    assert_eq!(found, [LOGIN_SPRAY]);
}

fn server() -> Target {
    Target { id: "t_0a1b2c3d".into(), kind: Kind::Server, value: "web1".into(), label: "My server".into(), added_at: String::new(), cloud_code: false }
}

#[test]
fn an_alert_says_the_rule_in_fixed_words_and_proposes_nothing() {
    let mut all = judged(sprayed(8, 1, |_| ip(1)), missing(30, 1, |_| ip(1)));
    all.extend(judged(guessed(10, 1, |_| ip(1), true), walk(20, 1, 1, 20, |_| ip(1))));
    all.extend(judged(vec![], stages([5, 3, 5, 0], 1, |_| ip(1))));
    all.extend(judged(vec![], refused_then_on(20, 20, 1, |_| ip(1))));
    all.extend(judged((0..8).map(|i| login(u64::from(i), ip(i), Login::Failed, 7)).collect(), vec![]));
    all.extend(judged(vec![], vec![web(0, ip(1), Method::Get, 404, PathClass::Decoy)]));
    let seen: HashSet<&str> = all.iter().map(|s| s.rule).collect();
    assert_eq!(seen.len(), RULES.len());
    for sign in &all {
        let h = hit(sign, &server());
        assert_eq!(h.proposal, "", "{}", h.rule);
        assert!(h.title.starts_with("My server: ") && h.key.starts_with(&format!("signs:{}:t_0a1b2c3d:", h.rule)), "{h:?}");
        assert!(h.threshold.is_none() && h.cooldown.as_secs() == 3600);
        assert!(h.evidence.contains("ATT&CK (our mapping): T1"), "{}", h.evidence);
        assert!(!h.cause.contains(INSIDE), "a public address");
    }
    for private in ["192.168.1.9", "127.0.0.1", "169.254.3.3", "fd00::1", "fe80::1", "::1"] {
        let found = judged(sprayed(8, 1, |_| private.parse().unwrap()), vec![]);
        assert!(hit(&found[0], &server()).cause.ends_with(INSIDE), "{private}");
    }
}

/// None of these is a machine health rule: acknowledging one through the agent asks every time.
#[test]
fn acknowledging_a_sign_always_asks() {
    let dir = tempfile::Builder::new().prefix("kagent-s6-").tempdir().unwrap();
    let (events, _rx) = tokio::sync::broadcast::channel(8);
    let alerts = crate::watch::AlertManager::new(dir.path().join("alerts.json"), events, None, false);
    for rule in RULES.iter().chain(&HOST_RULES).map(|r| r.id).chain([HOST_MORE, HOST_STUCK]) {
        let mut h = hit(&judged(sprayed(8, 1, |_| ip(1)), vec![])[0], &server());
        (h.rule, h.key, h.severity) = (rule, rule.to_string(), Severity::Info);
        assert!(crate::watch::ack::always_asks(&alerts.hit(h).unwrap()), "{rule}");
    }
}

#[test]
fn every_rule_cites_the_table_and_every_id_of_the_table_is_cited() {
    let table: HashSet<&str> = ATTACK.iter().map(|a| a.0).collect();
    for rule in RULES.iter().chain(&HOST_RULES) {
        assert!(!rule.attack.is_empty() && rule.attack.iter().all(|id| table.contains(id)), "{}", rule.id);
    }
    for id in &table {
        assert!(RULES.iter().chain(&HOST_RULES).any(|r| r.attack.contains(id)), "{id} is cited by no rule");
    }
}

#[test]
fn the_window_is_capped_and_says_what_it_dropped() {
    let mut window = Window::default();
    let many = |n: usize| (0..n).map(|i| web((i / 1000) as u64, ip(1), Method::Get, 200, PathClass::Other)).collect::<Vec<_>>();
    window.add(vec![], many(EVENTS_MAX + 7));
    assert_eq!((window.len(), window.dropped), (EVENTS_MAX, 7));
    window.judge(false, &|_| false, NOW);
    assert_eq!(window.dropped, 7, "the window still lacks them");
    window.add(vec![], vec![web(KEEP_SECS + 100, ip(1), Method::Get, 200, PathClass::Other)]);
    window.judge(false, &|_| false, NOW);
    assert_eq!((window.len(), window.dropped), (1, 0), "past the window nothing is lacking");
    let mut window = Window::default();
    let source = |i: usize| IpAddr::from(u32::try_from(i).unwrap().to_be_bytes());
    window.add(vec![], (0..SOURCES_MAX + 3).map(|i| web((i / 100) as u64, source(i), Method::Get, 200, PathClass::Other)).collect::<Vec<_>>());
    assert_eq!((window.sources(), window.dropped), (SOURCES_MAX, 3));
}
