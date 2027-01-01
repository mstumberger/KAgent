//! A firewall that was not read is not "no firewall" (security-checks.md section 18.3).

use super::checks::{self, Outcome};
use super::server_state;
use super::tests_server_rig::{proven, ran, rows, Fake};

const NONE_SEEN: &str = "No firewall is seen to be active";

/// Shell for the fake ssh that runs the script it was given under `sh`, with stubs only: `timeout` ends `systemctl is-active` as
/// taking too long.
fn too_slow(f: &Fake, token: &str) -> String {
    let bin = f.dir.join("stubs");
    std::fs::create_dir_all(&bin).unwrap();
    kagent_core::testkit::write_program(bin.join("timeout"), "#!/bin/sh\nshift\ncase \"$*\" in *is-active*) exit 124;; esac\nexec \"$@\"\n");
    kagent_core::testkit::write_program(bin.join("systemctl"), "#!/bin/sh\nexit 0\n");
    let bin = bin.display();
    // Only the stubs: a system folder behind them could hold the real programs.
    format!("if [ -z \"$T\" ]; then echo 'kagent-check={token}'; exit 0; fi\nsed 's|:/usr/sbin:/sbin||' \"$d/input\" | PATH='{bin}' /bin/sh")
}

#[tokio::test]
async fn a_firewall_row_that_timed_out_finds_nothing_and_fixes_nothing() {
    let (r, f, t) = proven(&[]).await;
    let token = r.sec.store.proof(&t).unwrap().token;
    let findings = || r.sec.store.findings(Some(&t.id), None, r.sec.now()).unwrap();
    let not_checked = || r.sec.not_checked(|_| true).unwrap().join("\n");
    f.plays(&too_slow(&f, &token));
    assert_eq!(ran(&r, &t, checks::SERVER_SERVICES).await, Outcome::Ran);
    assert!(findings().iter().all(|f| f.title != NONE_SEEN), "{:?}", findings());
    assert!(not_checked().contains("not checked (took too long): the firewall services"), "{}", not_checked());
    // A finding of an earlier run that read the firewall stays open.
    f.plays(&super::tests_server_rig::server_play(&token, &[("firewall-units", 0, "inactive\ninactive\ninactive"), ("ufw", 78, ""), ("nft", 78, "")]));
    assert_eq!(ran(&r, &t, checks::SERVER_SERVICES).await, Outcome::Ran);
    assert!(findings().iter().any(|f| f.title == NONE_SEEN && f.state == "open"));
    f.plays(&too_slow(&f, &token));
    assert_eq!(ran(&r, &t, checks::SERVER_SERVICES).await, Outcome::Ran);
    let kept = findings().into_iter().find(|f| f.title == NONE_SEEN).unwrap();
    assert!(kept.state == "open" && kept.caveat.contains("Not read this time"), "{kept:?}");
}

#[test]
fn a_ufw_or_nft_row_that_failed_gives_no_verdict() {
    let off = ("firewall-units", 0, "inactive\ninactive\ninactive");
    let none_seen = |given: &[(&str, i32, &str)]| server_state::services(&rows(given)).report("web1").found.iter().any(|f| f.title == NONE_SEEN);
    for status in [1, 124, 143] {
        assert!(!none_seen(&[off, ("ufw", status, ""), ("nft", 78, "")]), "ufw {status}");
        assert!(!none_seen(&[off, ("ufw", 78, ""), ("nft", status, "")]), "nft {status}");
    }
    assert!(!none_seen(&[off, ("nft", 78, "")]), "a row with no end");
    // Root only is the usual answer for another login: the services still tell what they tell.
    assert!(none_seen(&[off, ("ufw", 77, ""), ("nft", 77, "")]));
    assert!(none_seen(&[off, ("ufw", 78, ""), ("nft", 78, "")]));
    // Three services were asked: fewer answers are not three times "inactive".
    for short in ["", "inactive"] {
        assert!(!none_seen(&[("firewall-units", 0, short), ("ufw", 78, ""), ("nft", 78, "")]), "{short:?}");
    }
}
