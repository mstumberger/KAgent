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
    assert!(w.raised()[0].title.contains("fe80::1 "), "{}", w.raised()[0].title);
    // With "Failed" lines beside them, one try is not counted twice.
    let w = watched().await;
    let lines: String = (0..5).map(|i| failed(&w, "203.0.113.9", "root") + &format!("{at} web1 sshd[{i}]: Connection closed by authenticating user root 203.0.113.9 port 22 [preauth]\n")).collect();
    w.says("auth", &(lines + &format!("{at} web1 sshd[9]: Accepted password for root from 203.0.113.9 port 22 ssh2\n")));
    w.tick().await;
    assert_eq!(rules(&w), Vec::<String>::new());
}
