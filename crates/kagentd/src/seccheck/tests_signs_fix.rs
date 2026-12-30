//! Tests of what the security review of the attack signs found (brief S6f); the rig is that of `tests_signs_run.rs`.

use super::signs_run::*;
use super::tests_signs_run::{failed, missing, watch, Watch};

fn rules(w: &Watch) -> Vec<String> {
    w.raised().into_iter().map(|a| a.rule).collect()
}

/// A watched server after its first look.
async fn watched() -> Watch {
    let w = watch().await;
    w.switch(false, &[]);
    w.tick().await;
    w
}

/// F1: an agent of 9 KiB, as nginx writes non-ASCII bytes, does not hide its sender or anyone else.
#[tokio::test]
async fn long_lines_neither_hide_their_sender_nor_others() {
    let agent = "\\x80".repeat(2300);
    let w = watched().await;
    w.web_log(&(missing(&w, "203.0.113.9", 40, "/a", "x") + &missing(&w, "198.51.100.9", 41, "/b", &agent)));
    w.tick().await;
    let titles: Vec<String> = w.raised().into_iter().map(|a| a.title).collect();
    assert!(titles.iter().any(|t| t.contains("203.0.113.9")), "{titles:?}");
    let w = watched().await;
    w.web_log(&missing(&w, "203.0.113.9", 40, "/a", &agent));
    w.tick().await;
    assert_eq!(rules(&w), ["srv-probe-burst"], "the sender of long lines is judged");
    // A long path and a long user name push the status past 8 KiB: it is read all the same.
    let w = watched().await;
    w.web_log(&missing(&w, "203.0.113.9", 40, &format!("/{agent}"), "x").replace("- - [", &format!("- {agent} [")));
    w.tick().await;
    assert_eq!(rules(&w), ["srv-probe-burst"]);
}

/// F1: lines that cannot be read, long or short, never clear the events that could.
#[tokio::test]
async fn a_foreign_format_beside_the_log_clears_nothing() {
    for junk in [format!("{}\n", "j".repeat(9000)), "{\"json\":1}\n".to_string()] {
        let w = watched().await;
        w.web_log(&(missing(&w, "203.0.113.9", 40, "/a", "x") + &junk.repeat(41)));
        w.tick().await;
        assert_eq!(rules(&w), ["srv-probe-burst"], "{}", &junk[..5]);
        let expected = if junk.len() > 100 { READ } else { NOT_COMBINED };
        assert_eq!(w.state().unwrap(), expected, "lines over 8 KiB do not say what format the log has");
    }
}

/// F15: a key-only server writes no "Failed" line, only that the connection was closed.
#[tokio::test]
async fn closed_connections_of_a_key_only_server_are_failed_logins() {
    let w = watched().await;
    let at = w.now().format("%Y-%m-%dT%H:%M:%S+0000").to_string();
    let lines: String = (0..8).map(|i| format!("{at} web1 sshd[5]: Connection closed by authenticating user u{i} fe80::1%eth0 port 22 [preauth]\n")).collect();
    w.says("auth", &lines);
    w.tick().await;
    assert_eq!(rules(&w), ["srv-login-spray"]);
    assert!(w.raised()[0].title.contains("fe80::/64 "), "{}", w.raised()[0].title);
    // With "Failed" lines beside them, one try is not counted twice.
    let w = watched().await;
    let lines: String = (0..5).map(|i| failed(&w, "203.0.113.9", "root") + &format!("{at} web1 sshd[{i}]: Connection closed by authenticating user root 203.0.113.9 port 22 [preauth]\n")).collect();
    w.says("auth", &(lines + &format!("{at} web1 sshd[9]: Accepted password for root from 203.0.113.9 port 22 ssh2\n")));
    w.tick().await;
    assert_eq!(rules(&w), Vec::<String>::new());
}

/// `n` missing pages of one source, short lines.
fn gone(w: &Watch, source: &str, n: usize) -> String {
    missing(w, source, n, "/g", "x")
}

/// F2: one /64 is one source, whatever addresses it takes inside.
#[tokio::test]
async fn an_ipv6_source_is_its_64() {
    let w = watched().await;
    let lines: String = (1..=300).map(|i| gone(&w, &format!("2001:db8:1:2::{i:x}"), 1)).collect();
    w.web_log(&lines);
    w.tick().await;
    assert_eq!(rules(&w), ["srv-probe-burst"]);
    assert!(w.raised()[0].title.contains("2001:db8:1:2::/64 "), "{}", w.raised()[0].title);
    // One trusted address of a /64 covers the /64.
    let w = watch().await;
    w.switch(false, &["2001:db8:1:2::5"]);
    w.tick().await;
    w.web_log(&gone(&w, "2001:db8:1:2:aaaa::1", 40));
    w.tick().await;
    assert_eq!(rules(&w), Vec::<String>::new());
}

/// F2: whatever the server answers, a pass raises five alerts and one that counts the rest.
#[tokio::test]
async fn a_pass_raises_at_most_five_alerts_and_one_for_the_rest() {
    let w = watched().await;
    let lines: String = (0..100).map(|i| gone(&w, &format!("198.51.{i}.9"), 30)).collect();
    let spray: String = (0..8).map(|i| failed(&w, "203.0.113.200", &format!("u{i}"))).collect();
    w.web_log(&lines);
    w.says("auth", &spray);
    w.tick().await;
    let raised = w.raised();
    assert_eq!(raised.len(), 6, "{}", raised.len());
    assert!(raised.iter().any(|a| a.rule == "srv-login-spray"), "the highest severity is told first");
    let more = raised.iter().find(|a| a.rule == "srv-signs-more").expect("the rest is counted");
    assert_eq!((more.severity, more.proposal.as_str()), (crate::watch::Severity::Review, ""));
    assert!(more.title.contains(" 96 "), "{}", more.title);
}

/// F10: one account failing from many addresses is everyday noise for `root`: review, and each account is told.
#[tokio::test]
async fn spreads_on_two_accounts_are_both_told() {
    let w = watched().await;
    let spread = |w: &Watch, account: &str| (0..8).map(|i| failed(w, &format!("203.0.113.{i}"), account)).collect::<String>();
    w.says("auth", &spread(&w, "root"));
    w.tick().await;
    w.says("auth", &spread(&w, "admin"));
    w.tick().await;
    let raised = w.raised();
    assert_eq!(raised.len(), 2, "{raised:?}");
    assert!(raised.iter().all(|a| a.rule == "srv-login-spray" && a.severity == crate::watch::Severity::Review), "{raised:?}");
    let said = serde_json::to_string(&raised).unwrap();
    assert!(!said.contains("root") && !said.contains("admin"), "{said}");
}

/// Requests of one source as nginx writes them: `(how many, request, status)`.
fn requests(w: &Watch, source: &str, of: &[(usize, &str, u16)]) -> String {
    let at = w.now().format("%d/%b/%Y:%H:%M:%S +0000");
    let lines = of.iter().flat_map(|(n, request, status)| std::iter::repeat_n((request, status), *n));
    lines.map(|(request, status)| format!("{source} - - [{at}] \"{request} HTTP/1.1\" {status} 10 \"-\" \"x\"\n")).collect()
}

/// F3: pages whose address ends in `/` are no folder listings, and a login that worked is no attempt to break in.
#[tokio::test]
async fn a_visitor_and_an_editor_show_no_stages() {
    let w = watched().await;
    let visitor = requests(&w, "203.0.113.9", &[(3, "GET /blog/post/", 200), (10, "GET /assets/site.css", 200), (3, "POST /login", 200)]);
    let editor = requests(&w, "198.51.100.9", &[(20, "GET /wp-admin/", 200), (6, "GET /wp-admin/post.php", 200), (3, "GET /blog/", 200), (3, "POST /wp-login.php", 302), (2, "POST /wp-login.php", 200)]);
    w.web_log(&(visitor + &editor));
    w.tick().await;
    assert_eq!(rules(&w), Vec::<String>::new());
    // Folders that are refused, or asked for with a listing's sort links, with probes and refused logins: the stages of an attacker.
    for listing in [("GET /backup/", 403), ("GET /old/?C=M;O=A", 200)] {
        let w = watched().await;
        w.web_log(&requests(&w, "203.0.113.9", &[(3, listing.0, listing.1), (5, "GET /.env", 404), (3, "POST /login", 401)]));
        w.tick().await;
        assert_eq!(rules(&w), ["srv-multi-stage"], "{listing:?}");
    }
    // Without probing, three other stages are not one.
    let w = watched().await;
    w.web_log(&requests(&w, "203.0.113.9", &[(5, "GET /a", 200), (3, "GET /backup/", 403), (3, "POST /login", 401)]));
    w.tick().await;
    assert_eq!(rules(&w), Vec::<String>::new());
}
