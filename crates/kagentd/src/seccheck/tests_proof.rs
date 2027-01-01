//! The proof of a site (security-checks.md section 14): no network, the fake resolver and fetcher of the rig.

use super::proof::{look, Answer};
use super::store::ProofState;
use super::test_rig::{rig, Rig, DAY};

async fn looked(r: &Rig, token: &str) -> super::proof::Look {
    look(r.net.clone(), r.net.as_ref(), "example.org", token).await
}

#[tokio::test]
async fn the_right_line_proves_it_and_only_the_well_known_file_is_read() {
    let r = rig();
    r.net.answer(200, "  kagent-check=abc\n");
    let l = looked(&r, "abc").await;
    assert_eq!((l.problem, l.addresses.len()), (None, 1));
    assert_eq!(*r.net.fetched.lock().unwrap(), ["https://example.org/.well-known/kagent-check.txt"]);
}

#[tokio::test]
async fn a_private_loopback_link_local_or_metadata_address_is_refused_and_nothing_is_fetched() {
    let r = rig();
    r.net.answer(200, "kagent-check=abc");
    for address in ["10.0.0.7", "192.168.1.9", "127.0.0.1", "0.0.0.0", "0.1.2.3", "169.254.169.254", "100.64.0.1", "100.100.100.200", "168.63.129.16", "192.0.0.192", "224.0.0.1", "240.0.0.1", "::1", "fe80::1", "fd00:ec2::254", "::ffff:10.0.0.1", "64:ff9b::a00:1", "2002:a9fe:a9fe::1", "64:ff9b:1::5db8:d822", "fec0::1", "feff::1", "2001:0:4136:e378:8000:63bf:3fff:fdd2"] {
        // One bad address among good ones refuses the name.
        r.net.resolves_to(&["93.184.216.34", address]);
        let l = looked(&r, "abc").await;
        assert!(l.address_refused && l.problem.unwrap().contains("not a public address"), "{address}");
    }
    assert_eq!(r.net.fetches(), 0);
}

#[tokio::test]
async fn a_redirect_is_recorded_and_not_followed() {
    let r = rig();
    *r.net.answer.lock().unwrap() = Some(Ok(Answer { status: 302, location: Some("https://other.example.net/x".into()), ..Default::default() }));
    let l = looked(&r, "abc").await;
    assert_eq!(l.redirect.as_deref(), Some("other.example.net"));
    assert!(l.problem.unwrap().contains("not followed"));
    assert_eq!(r.net.fetches(), 1);
}

#[tokio::test]
async fn a_wrong_token_a_404_and_a_body_over_4_kib_fail() {
    let r = rig();
    for (status, body) in [(200, "kagent-check=other".to_string()), (200, "abc".into()), (404, "kagent-check=abc".into()), (200, format!("kagent-check=abc{}", " ".repeat(5000)))] {
        r.net.answer(status, &body);
        assert!(looked(&r, "abc").await.problem.is_some(), "{status} {}", body.len());
    }
    *r.net.answer.lock().unwrap() = Some(Ok(Answer { status: 200, body: b"kagent-check=abc".to_vec(), too_long: true, ..Default::default() }));
    assert!(looked(&r, "abc").await.problem.unwrap().contains("4 KiB"));
    r.net.answer(200, "kagent-check=");
    assert!(looked(&r, "").await.problem.is_some(), "no token proves nothing");
}

#[test]
fn after_30_days_the_proof_is_lapsed_until_a_new_success() {
    let r = rig();
    let (t, _) = r.site("example.org");
    let state = || r.sec.store.proof(&t).unwrap().state(r.sec.now());
    assert_eq!(state(), ProofState::Unproven);
    r.sec.store.proof_result(&t, Ok(("file", r.sec.now()))).unwrap();
    r.pass(30 * DAY);
    assert_eq!(state(), ProofState::Proven);
    r.sec.store.proof_result(&t, Err("no")).unwrap();
    assert_eq!((state(), r.sec.store.proof(&t).unwrap().problem.as_deref()), (ProofState::Proven, Some("no")), "a failure keeps the last success and says why");
    r.pass(1);
    assert_eq!(state(), ProofState::Lapsed);
    r.sec.store.proof_result(&t, Ok(("file", r.sec.now()))).unwrap();
    assert_eq!(state(), ProofState::Proven);
}
