//! The cap on new alerts of this PC (security-checks.md section 19.7 H6): acknowledged ones count when they come back, the oldest find
//! waits first and a grown rest is told again.

use sha2::{Digest, Sha256};

use super::host_pass::{ThisPc, ALERTS_MAX};
use super::signs_rules::{HOST_MORE, HOST_PROXY_CA};
use super::tests_host_pass::{certificates, desk, file, Desk};
use crate::watch::ack::AckedBy;
use crate::watch::{AlertManager, AlertStatus};

/// A process that trusts its own certificate file `name`.
fn trusts(d: &Desk, pid: u32, name: &str) {
    let path = file(&d.fake, name, &certificates(1));
    d.fake.process(pid, "node", &[("SSL_CERT_FILE", &path)]);
}

fn ack_all(d: &Desk) {
    for a in d.alerts.list(true, 100) {
        d.alerts.ack(&a.id, None, AckedBy::new("owner")).unwrap();
    }
}

fn open(alerts: &AlertManager, rule: &str) -> usize {
    alerts.list(true, 100).iter().filter(|a| a.rule == rule).count()
}

/// After a restart the alert manager no longer knows what it raised lately: an acknowledged find comes back as a new alert.
#[test]
fn acknowledged_finds_that_come_back_take_their_place_in_the_cap() {
    let d = desk();
    for pid in 1..=5 {
        trusts(&d, pid, &format!("ca{pid}.pem"));
    }
    d.pc.pass();
    d.pc.pass();
    assert_eq!(open(&d.alerts, HOST_PROXY_CA), 5);
    ack_all(&d);
    let (events, _) = tokio::sync::broadcast::channel(64);
    let alerts = AlertManager::new(d.r.dir.path().join("alerts.json"), events, None, false);
    let pc = ThisPc::new(d.r.sec.clone(), alerts.clone(), d.fake.root());
    pc.pass();
    assert_eq!((open(&alerts, HOST_PROXY_CA), open(&alerts, HOST_MORE)), (ALERTS_MAX, 1));
}

#[test]
fn a_find_that_did_not_fit_is_told_before_newer_ones() {
    let d = desk();
    let first = |name: &str| Sha256::digest(d.fake.dir.path().join(name).to_str().unwrap().as_bytes())[0];
    // Names whose key sorts after, and before, everything else.
    let real = (0..).map(|i| format!("real{i}.pem")).find(|n| first(n) >= 0xf0).unwrap();
    let mut decoys = (0..).map(|i| format!("decoy{i}.pem")).filter(|n| first(n) < 0x80);
    let real_path = d.fake.dir.path().join(&real).to_str().unwrap().to_string();
    trusts(&d, 100, &real);
    for _ in 0..2 {
        for pid in 1..=ALERTS_MAX as u32 {
            trusts(&d, pid, &decoys.next().unwrap());
        }
        d.pc.pass();
    }
    assert!(d.raised().iter().any(|a| a.evidence[0]["text"].as_str().unwrap().contains(&real_path)), "starved by newer finds");
}

#[test]
fn a_rest_that_grew_is_told_again() {
    let d = desk();
    for pid in 1..=5 {
        trusts(&d, pid, &format!("ca{pid}.pem"));
    }
    d.pc.pass();
    ack_all(&d);
    let more = |d: &Desk| d.raised().into_iter().find(|a| a.rule == HOST_MORE).unwrap();
    // The same two, now told: nothing further, and nothing new.
    d.pc.pass();
    assert_eq!(more(&d).status, AlertStatus::Acked);
    for pid in 6..=13 {
        trusts(&d, pid, &format!("ca{pid}.pem"));
    }
    d.pc.pass();
    let grown = more(&d);
    assert_eq!((grown.status, grown.evidence[0]["text"].as_str()), (AlertStatus::Open, Some("further finds: 5")));
    for pid in 14..=20 {
        trusts(&d, pid, &format!("ca{pid}.pem"));
    }
    d.pc.pass();
    assert_eq!(more(&d).evidence[0]["text"].as_str(), Some("further finds: 9"), "an open one says the new number");
}
