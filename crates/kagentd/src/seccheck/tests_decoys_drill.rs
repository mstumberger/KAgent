//! The drill of the decoy paths (security-checks.md section 19.8, Y4, Y5 and Y7): timelines of log LINES through the real parser and
//! judge. The passes on the fake server are `tests_decoys_passes`.

use std::net::IpAddr;

use super::settings::{Kind, Target};
use super::signs_alert::{hit, SOURCE_UNKNOWN};
use super::signs_class::Keys;
use super::signs_decoys::Decoys;
use super::signs_event::{Login, LoginEvent, PathClass, WebEvent};
use super::signs_judge::Sign;
use super::signs_lines::{self, Parsed};
use super::signs_rules::*;
use super::signs_window::{Window, ALERTS_MAX, COOLDOWN_SECS, DECOYS_MAX, EVENTS_MAX, SOURCES_MAX};
use crate::watch::Severity;

const NOW: i64 = 1_800_000_000;
pub(super) const SLASH: &str = "/old-abc123def456/";
const FILE: &str = "/dump-zz9zz9zz9zz9.sql";

pub(super) fn decoys() -> Decoys {
    Decoys::of(vec![SLASH.into(), FILE.into()])
}

fn server() -> Target {
    Target { id: "t_0a1b2c3d".into(), kind: Kind::Server, value: "web1".into(), label: "My server".into(), added_at: String::new(), cloud_code: false }
}

/// One line as nginx writes it, `at` seconds into the hour.
fn line(at: u64, source: &str, request: &str, status: u16, referer: &str, agent: &str) -> String {
    format!("{source} - - [15/Jan/2027:08:{:02}:{:02} +0000] \"{request}\" {status} 10 \"{referer}\" \"{agent}\"", at / 60, at % 60)
}

fn get(at: u64, source: &str, path: &str) -> String {
    line(at, source, &format!("GET {path} HTTP/1.1"), 404, "-", "x")
}

fn parsed(lines: &[String], decoys: &Decoys) -> Vec<WebEvent> {
    let keys = Keys::default();
    lines
        .iter()
        .map(|l| match signs_lines::web(l.as_bytes(), &keys, decoys) {
            Parsed::Event(e) => e,
            other => panic!("{l}: {other:?}"),
        })
        .collect()
}

fn judged(lines: &[String], behind_proxy: bool, trusted: &dyn Fn(IpAddr) -> bool) -> Vec<Sign> {
    let mut window = Window::default();
    window.add([], parsed(lines, &decoys()));
    window.judge(behind_proxy, trusted, NOW)
}

fn rules(lines: &[String]) -> Vec<&'static str> {
    judged(lines, false, &|_| false).iter().map(|s| s.rule).collect()
}

#[test]
fn a_touch_alone_is_one_high_alert_in_fixed_words() {
    let found = judged(&[get(1, "203.0.113.9", SLASH), get(9, "203.0.113.9", &format!("{FILE}?token=x"))], false, &|_| false);
    assert_eq!(found.iter().map(|s| (s.rule, s.count, s.severity())).collect::<Vec<_>>(), [(DECOY, 2, Severity::High)]);
    let h = hit(&found[0], &server());
    assert_eq!(h.title, "My server: 203.0.113.9 asked for a decoy path");
    assert_eq!(h.key, "signs:srv-decoy-touch:t_0a1b2c3d:203.0.113.9");
    assert_eq!(h.cause, rule_of(DECOY).says);
    assert_eq!(
        h.evidence,
        "from 2027-01-15 08:00:01 UTC to 2027-01-15 08:00:09 UTC\ncount: 2\nsource: 203.0.113.9\nto refuse this address in nginx: `deny 203.0.113.9;`\nNot if this is your own address, a proxy or a shared network: a link on another page can make anyone's browser ask for the path.\nATT&CK (our mapping): T1595 Active Scanning"
    );
    assert_eq!(h.proposal, "");
    // An IPv6 source is its /64, printed from the parsed address.
    let six = judged(&[get(1, "2001:DB8:1:2:3:4:5:6", SLASH)], false, &|_| false);
    assert!(hit(&six[0], &server()).evidence.contains("`deny 2001:db8:1:2::/64;`"));
}

#[test]
fn status_method_and_a_missing_last_slash_do_not_matter() {
    for request in [format!("POST {SLASH} HTTP/1.1"), format!("HEAD {FILE} HTTP/2.0"), format!("GET {} HTTP/1.1", SLASH.trim_end_matches('/'))] {
        for status in [200, 403, 500] {
            assert_eq!(rules(&[line(1, "203.0.113.9", &request, status, "-", "x")]), [DECOY], "{request} {status}");
        }
    }
}

#[test]
fn a_near_miss_is_nothing() {
    let long = format!("{FILE}.old");
    let encoded = SLASH.replacen('o', "%6f", 1);
    let query = format!("/search?q={FILE}");
    let doubled = format!("/{FILE}");
    let absolute = format!("http://example.org{FILE}");
    let no_slash_added = format!("{FILE}/");
    let paths = [SLASH.to_uppercase(), FILE.to_uppercase(), encoded, long, query, doubled, absolute, no_slash_added];
    for path in &paths {
        assert!(rules(&[get(1, "203.0.113.9", path)]).is_empty(), "{path}");
    }
    let elsewhere = [
        line(1, "203.0.113.9", "GET / HTTP/1.1", 200, &format!("https://example.org{FILE}"), "x"),
        line(2, "203.0.113.9", "GET / HTTP/1.1", 200, "-", FILE),
        line(3, "203.0.113.9", &format!("GET {FILE}"), 400, "-", "x"),
        line(4, "203.0.113.9", &format!("GET {FILE} SPDY/3"), 400, "-", "x"),
        line(5, "203.0.113.9", &format!("GET {FILE} HTTP/1.1 extra"), 400, "-", "x"),
    ];
    assert!(rules(&elsewhere).is_empty());
}

#[test]
fn inside_a_probe_burst_the_decoy_comes_first_and_the_cap_never_cuts_it() {
    let mut lines: Vec<String> = (0..40).map(|i| get(i, "203.0.113.9", &format!("/a{i}x"))).collect();
    lines.push(get(41, "203.0.113.9", FILE));
    assert_eq!(rules(&lines), [DECOY, PROBE_BURST]);
    // Six other signs, more than are told, of the same severity and with higher counts.
    let mut lines = Vec::new();
    for n in 1..=6 {
        lines.extend((0..40).map(|i| get(i, &format!("198.51.100.{n}"), &format!("/a{i}x"))));
    }
    lines.push(get(41, "203.0.113.9", SLASH));
    let mut window = Window::default();
    window.add([], parsed(&lines, &decoys()));
    let found = window.judge(false, &|_| false, NOW);
    assert_eq!((found[0].rule, found.len(), window.further), (DECOY, ALERTS_MAX + 1, 1));
    // More decoy sources than the cap: all of them are told, beside the others.
    let many: Vec<String> = (1..=8).map(|n| get(1, &format!("198.51.100.{n}"), SLASH)).chain(lines).collect();
    let mut window = Window::default();
    window.add([], parsed(&many, &decoys()));
    let found = window.judge(false, &|_| false, NOW);
    assert_eq!((found.iter().filter(|s| s.rule == DECOY).count(), found.len(), window.further, window.further_decoys), (9, 9 + ALERTS_MAX, 1, 0));
    // Without an end it would push out every other alert: past 20 addresses an hour they are counted in one more decoy alert.
    let flood: Vec<String> = (1..=DECOYS_MAX + 7).map(|n| get(1, &format!("198.51.100.{n}"), SLASH)).collect();
    let mut window = Window::default();
    window.add([], parsed(&flood, &decoys()));
    assert_eq!((window.judge(false, &|_| false, NOW).len(), window.further_decoys), (DECOYS_MAX, 7));
    let more = super::signs_alert::more_decoys(7, &server());
    assert_eq!((more.rule, more.severity, more.key.as_str()), (DECOY, Severity::High, "signs:srv-decoy-touch:t_0a1b2c3d:more"));
}

/// Y5 and the caps of G8: a flood after the touch, of events and of sources, does not push it out.
#[test]
fn no_flood_pushes_a_touch_out_of_the_window() {
    for sources in [1, SOURCES_MAX + 10] {
        let mut window = Window::default();
        let touch = parsed(&[get(1, "203.0.113.9", SLASH)], &decoys());
        let base = parsed(&[get(30, "198.51.100.1", "/")], &decoys())[0];
        let flood = (0..EVENTS_MAX + 10).map(|i| {
            let n = u32::try_from(i % sources).unwrap();
            WebEvent { source: IpAddr::from((0x0a00_0000 + n).to_be_bytes()), ..base }
        });
        window.add([], touch.into_iter().chain(flood).collect::<Vec<_>>());
        assert!(window.dropped > 0);
        let found = window.judge(false, &|_| false, NOW);
        assert_eq!(found.first().map(|s| (s.rule, s.source)), Some((DECOY, Some("203.0.113.9".parse().unwrap()))), "{sources}");
    }
}

#[test]
fn behind_a_proxy_one_alert_without_any_address() {
    let lines = [get(1, "127.0.0.1", SLASH), get(2, "10.0.0.5", FILE)];
    // The log holds the proxy's address, so trusting it cannot silence a decoy.
    let found = judged(&lines, true, &|_| true);
    assert_eq!(found.iter().map(|s| (s.rule, s.source, s.count)).collect::<Vec<_>>(), [(DECOY, None, 2)]);
    let h = hit(&found[0], &server());
    assert_eq!((h.title.as_str(), h.key.as_str()), ("My server: a decoy path was asked for", "signs:srv-decoy-touch:t_0a1b2c3d:proxy"));
    assert!(h.evidence.contains(SOURCE_UNKNOWN) && h.severity == Severity::High, "{h:?}");
    let all = format!("{h:?}");
    for said in ["127.0.0.1", "10.0.0.5", "deny", "source:"] {
        assert!(!all.contains(said), "{said}: {all}");
    }
}

#[test]
fn a_trusted_source_is_not_judged_and_one_alert_an_hour() {
    let lines = [get(1, "203.0.113.9", SLASH)];
    assert!(judged(&lines, false, &|a| a == "203.0.113.9".parse::<IpAddr>().unwrap()).is_empty());
    let mut window = Window::default();
    window.add([], parsed(&lines, &decoys()));
    assert_eq!(window.judge(false, &|_| false, NOW).len(), 1);
    assert!(window.judge(false, &|_| false, NOW + 1).is_empty(), "an old event raises nothing");
    window.add([], parsed(&[get(5, "203.0.113.9", SLASH)], &decoys()));
    assert!(window.judge(false, &|_| false, NOW + 300).is_empty(), "within the hour");
    window.add([], parsed(&[get(7, "203.0.113.9", SLASH)], &decoys()));
    assert_eq!(window.judge(false, &|_| false, NOW + COOLDOWN_SECS).len(), 1);
}

/// Y7: with no decoys every line is classed and judged as before.
#[test]
fn without_decoys_the_same_lines_are_judged_as_before() {
    let mut lines: Vec<String> = (0..30).map(|i| get(i, "203.0.113.9", &format!("/a{i}x"))).collect();
    lines.extend([get(31, "203.0.113.9", SLASH), get(32, "203.0.113.9", FILE)]);
    let events = parsed(&lines, &Decoys::default());
    assert!(events.iter().all(|e| e.class != PathClass::Decoy));
    let mut window = Window::default();
    window.add([], events);
    let found = window.judge(false, &|_| false, NOW);
    assert_eq!(found.iter().map(|s| (s.rule, s.count)).collect::<Vec<_>>(), [(PROBE_BURST, 32)]);
}

/// R1: decoy alerts are apart from the cap, so they never push out what another rule found.
#[test]
fn five_decoy_sources_leave_the_other_rules_their_places() {
    let mut window = Window::default();
    let touches: Vec<String> = (1..=5).map(|n| get(1, &format!("198.51.100.{n}"), SLASH)).collect();
    let guesser: IpAddr = "203.0.113.9".parse().unwrap();
    let attempt = |at: u64, outcome| LoginEvent { at: 1_800_000_000 + at, source: guesser, outcome, account: 1 };
    let logins: Vec<LoginEvent> = (0..10).map(|i| attempt(i, Login::Failed)).chain([attempt(20, Login::Accepted)]).collect();
    window.add(logins, parsed(&touches, &decoys()));
    let found: Vec<&str> = window.judge(false, &|_| false, NOW).iter().map(|s| s.rule).collect();
    assert_eq!(found, [DECOY, DECOY, DECOY, DECOY, DECOY, LOGIN_AFTER]);
}

/// R2: every visitor can read robots.txt, so the addresses told one by one are a budget of one hour, not of one pass.
#[test]
fn twenty_addresses_an_hour_are_named_and_the_rest_counted() {
    let mut window = Window::default();
    let mut told = Vec::new();
    for pass in 0..4u64 {
        let lines: Vec<String> = (1..=20).map(|n| get(pass + 1, &format!("10.{pass}.0.{n}"), SLASH)).collect();
        window.add([], parsed(&lines, &decoys()));
        let found = window.judge(false, &|_| false, NOW + i64::try_from(pass).unwrap() * 300);
        told.push((found.len(), window.further_decoys));
    }
    assert_eq!(told, [(20, 0), (0, 20), (0, 20), (0, 20)]);
    // An hour after the first ones the budget is free again.
    window.add([], parsed(&[get(9, "10.9.0.1", SLASH)], &decoys()));
    assert_eq!(window.judge(false, &|_| false, NOW + COOLDOWN_SECS).len(), 1);
}

/// The evidence of one touch from `source`.
fn evidence_of(source: &str, behind_proxy: bool) -> (String, String) {
    let found = judged(&[get(1, source, SLASH)], behind_proxy, &|_| false);
    let h = hit(&found[0], &server());
    (h.evidence, h.cause)
}

/// R3: a line to paste that would refuse the owner, a proxy or the inside of a network is not offered, and an offered one warns.
#[test]
fn the_line_that_refuses_warns_and_is_left_out_for_an_inside_address() {
    const WARNING: &str = "Not if this is your own address, a proxy or a shared network: a link on another page can make anyone's browser ask for the path.";
    for inside in ["127.0.0.1", "10.0.0.1", "172.16.1.1", "192.168.1.9", "169.254.1.1", "100.64.0.1", "100.127.255.254", "::1", "fd00::1", "fe80::1", "::ffff:192.168.1.9"] {
        let (evidence, cause) = evidence_of(inside, false);
        assert!(!evidence.contains("deny") && !evidence.contains(WARNING), "{inside}: {evidence}");
        assert!(cause.ends_with(super::signs_alert::INSIDE), "{inside}");
    }
    for outside in ["203.0.113.9", "100.128.0.1", "100.63.255.255"] {
        let (evidence, cause) = evidence_of(outside, false);
        assert!(evidence.contains(&format!("\nto refuse this address in nginx: `deny {outside};`\n{WARNING}\n")), "{evidence}");
        assert!(cause.contains("most likely someone is looking for hidden things"), "{cause}");
    }
    let (evidence, _) = evidence_of("2001:DB8:1:2:3:4:5:6", false);
    assert!(evidence.contains(&format!("\nto refuse this network in nginx: `deny 2001:db8:1:2::/64;`\n{WARNING}\n")), "{evidence}");
    for source in ["203.0.113.9", "192.168.1.9", "2001:db8::1"] {
        let (evidence, _) = evidence_of(source, true);
        assert!(!evidence.contains("deny") && !evidence.contains(source) && !evidence.contains(WARNING), "{evidence}");
    }
}

/// R5: the folder's name is 12 random characters, so whatever is asked for below it was asked for by somebody who read it.
#[test]
fn a_path_below_a_decoy_folder_is_a_touch_too() {
    let under = format!("{SLASH}index.php");
    let deeper = format!("{SLASH}a/b?c=d");
    for path in [under.as_str(), deeper.as_str()] {
        assert_eq!(rules(&[get(1, "203.0.113.9", path)]), [DECOY], "{path}");
    }
    let short = SLASH.trim_end_matches('/');
    let beside = format!("{short}x");
    let beside_under = format!("{short}x/index.php");
    let prefix = &short[..short.len() - 1];
    let file_under = format!("{FILE}/index.php");
    for path in [beside.as_str(), beside_under.as_str(), prefix, "/old-", "/", file_under.as_str()] {
        assert!(rules(&[get(1, "203.0.113.9", path)]).is_empty(), "{path}");
    }
}
