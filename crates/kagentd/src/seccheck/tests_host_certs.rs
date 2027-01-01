//! `host-proxy-ca` (security-checks.md section 19.7 H4 and H6): one alert per certificate file, its processes counted, its text kept
//! current and only the certificates hashed.

use sha2::{Digest, Sha256};

use super::tests_host_pass::{certificates, desk, file};
use crate::watch::ack::AckedBy;
use crate::watch::{Alert, AlertStatus, Severity};

fn text(alert: &Alert) -> &str {
    alert.evidence[0]["text"].as_str().unwrap()
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn one_certificate_file_is_one_alert_whoever_uses_it() {
    let d = desk();
    let one = file(&d.fake, "ca.pem", &certificates(1));
    for (pid, comm) in [(10, "node"), (11, "curl"), (12, "node"), (13, "git"), (14, "wget")] {
        d.fake.process(pid, comm, &[("SSL_CERT_FILE", &one)]);
    }
    d.fake.process(15, "python3", &[("SSL_CERT_FILE", &one), ("HTTPS_PROXY", "x")]);
    d.pc.pass();
    let raised = d.raised();
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(raised[0].dedupe_key, format!("signs:host-proxy-ca:this-pc:{}", &hex(one.as_bytes())[..12]));
    assert_eq!(raised[0].severity, Severity::High);
    let said = text(&raised[0]);
    assert!(said.starts_with("programs: 'curl', 'git', 'node'\ndistinct program names: 5\nprocesses: 6\nexample process id: 15\n"), "{said}");
}

#[test]
fn a_process_counts_once_and_a_trusted_program_not_at_all() {
    let d = desk();
    let one = file(&d.fake, "ca.pem", &certificates(1));
    d.fake.process(10, "node", &[("SSL_CERT_FILE", &one), ("CURL_CA_BUNDLE", &one), ("GIT_SSL_CAINFO", &one)]);
    d.fake.process(11, "mitmproxy", &[("SSL_CERT_FILE", &one), ("HTTP_PROXY", "x")]);
    d.r.owner_sets(serde_json::json!({"signs": {"trustedPrograms": ["mitmproxy"]}}));
    d.pc.pass();
    let alert = d.raised().remove(0);
    let said = text(&alert);
    assert!(said.contains("\nprocesses: 1\n") && said.contains("distinct program names: 1\n") && !said.contains("mitmproxy"), "{said}");
    assert!(said.contains("certificate variables: CURL_CA_BUNDLE, GIT_SSL_CAINFO, SSL_CERT_FILE\n"), "{said}");
    assert_eq!(alert.severity, Severity::Review, "a trusted program's proxy is not counted");
}

#[test]
fn an_open_alert_that_rises_says_what_made_it_rise() {
    let d = desk();
    let one = file(&d.fake, "ca.pem", &certificates(1));
    d.fake.process(10, "node", &[("SSL_CERT_FILE", &one)]);
    d.pc.pass();
    assert!(!text(&d.raised()[0]).contains("proxy variables"));
    d.fake.process(11, "curl", &[("SSL_CERT_FILE", &one), ("HTTPS_PROXY", "x")]);
    d.pc.pass();
    let alert = d.raised().remove(0);
    assert_eq!((alert.severity, alert.status, d.raised().len()), (Severity::High, AlertStatus::Open, 1));
    let said = text(&alert);
    assert!(said.contains("proxy variables: HTTPS_PROXY") && said.contains("processes: 2") && said.contains("'curl'"), "{said}");
}

#[test]
fn only_the_certificates_of_a_file_are_hashed() {
    let d = desk();
    let around = |before: &str, block: &str| format!("{before}\n-----BEGIN CERTIFICATE-----\n{block}\n-----END CERTIFICATE-----\nafter {before}\n");
    let one = file(&d.fake, "ca.pem", &around("first", "AAAA"));
    d.fake.process(10, "node", &[("SSL_CERT_FILE", &one)]);
    d.pc.pass();
    let first = d.raised().remove(0);
    d.alerts.ack(&first.id, None, AckedBy::new("owner")).unwrap();
    // What stands around the certificate may be anybody's secret: it is neither hashed nor news.
    file(&d.fake, "ca.pem", &around("second", "AAAA"));
    d.pc.pass();
    let again = d.raised().remove(0);
    assert_eq!((again.status, again.count, &again.state), (AlertStatus::Acked, 1, &first.state));
    assert_eq!(first.state, Some(hex(b"\nAAAA\n")));
    file(&d.fake, "ca.pem", &around("second", "BBBB"));
    d.pc.pass();
    assert_eq!(d.raised()[0].status, AlertStatus::Open, "another certificate is news");
}
