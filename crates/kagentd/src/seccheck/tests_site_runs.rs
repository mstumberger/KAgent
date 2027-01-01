//! The site checks through a whole run (security-checks.md section 17.1, R6): only a registered target with a proof that holds is ever
//! asked. The proof goes to the rig's fake fetcher; the checks go to a fake site on this machine.

use std::sync::Arc;

use super::checks::{Outcome, HEADERS, TLS};
use super::settings::Target;
use super::site_fetch::Net;
use super::test_rig::{deps, rig, Rig, DAY};
use super::tests_site_rig::{always, certs, http, https, loopback_too, ports, quick, Answer, CertSpec, Server, HOST};
use super::SecCheck;

pub struct Lab {
    pub r: Rig,
    pub sec: Arc<SecCheck>,
    pub site: Server,
    pub plain: Server,
}

/// The rig with a module whose site checks reach a fake site that answers `answer`.
pub async fn lab(answer: Answer) -> Lab {
    let r = rig();
    let c = certs(&CertSpec::default());
    let site = https(&c, answer).await;
    let plain = http(always(301, &["location: https://shop.example/"], b"")).await;
    let mut deps = deps(r.dir.path(), &r.net, &r.clock, &r.settings, &r.records);
    deps.site = Arc::new(Net::test(loopback_too, site.port, plain.port, Some(c.root.clone()), quick()));
    let sec = SecCheck::new(deps).unwrap();
    Lab { r, sec, site, plain }
}

impl Lab {
    /// Registered and verified by the file; from then on the name leads to the fake site.
    pub async fn proven(&self) -> Target {
        let target = self.sec.add_target(super::settings::Kind::Site, HOST, None).unwrap();
        let token = self.sec.store.proof(&target).unwrap().token;
        self.r.net.answer(200, &format!("kagent-check={token}"));
        self.r.net.resolves_to(&[]);
        self.sec.verify(&target.id, "owner").await.unwrap();
        self.r.net.resolves_to(&["127.0.0.1"]);
        target
    }

    pub fn asked(&self) -> usize {
        self.site.count() + self.plain.count()
    }

    pub async fn run(&self, target: &Target, check: &str) -> Outcome {
        self.sec.start(&target.id, check, "owner").await.unwrap().done.await.unwrap().outcome
    }
}

/// R1 and R6: no proof, a lapsed one, a failed second look and the switch off each send nothing.
#[tokio::test]
async fn without_a_proof_that_holds_nothing_is_sent() {
    let _ports = ports().await;
    let lab = lab(always(200, &[], b"")).await;
    let unproven = lab.sec.add_target(super::settings::Kind::Site, "other.example", None).unwrap();
    lab.r.net.resolves_to(&["127.0.0.1"]);
    for check in [TLS, HEADERS] {
        assert_eq!(lab.sec.start(&unproven.id, check, "owner").await.err().unwrap().code, "not_proven");
        // An address or a host is not an id (R6).
        assert_eq!(lab.sec.start(HOST, check, "owner").await.err().unwrap().code, "not_found");
    }
    let target = lab.proven().await;
    lab.r.pass(2 * DAY);
    lab.r.net.resolves_to(&[]);
    lab.r.net.answer(404, "");
    assert_eq!(lab.sec.start(&target.id, HEADERS, "owner").await.err().unwrap().code, "not_proven", "the second look failed");
    lab.r.pass(31 * DAY);
    assert_eq!(lab.sec.start(&target.id, HEADERS, "owner").await.err().unwrap().code, "lapsed");
    lab.r.owner_sets(serde_json::json!({"enabled": false}));
    assert_eq!(lab.sec.start(&target.id, HEADERS, "owner").await.err().unwrap().code, "off");
    assert_eq!(lab.asked(), 0);
}

#[tokio::test]
async fn a_proven_site_is_checked_and_what_was_found_is_kept() {
    let _ports = ports().await;
    let lab = lab(always(200, &[], b"<html></html>")).await;
    let target = lab.proven().await;
    assert_eq!(lab.run(&target, HEADERS).await, Outcome::Ran);
    assert_eq!((lab.site.count(), lab.plain.count()), (2, 1));
    let found = lab.sec.store.findings(Some(&target.id), Some("open"), lab.sec.now()).unwrap();
    assert!(found.len() >= 5 && found.iter().all(|f| f.check == HEADERS && !f.evidence.is_empty()), "{found:?}");
    assert!(lab.sec.store.assets(Some(&target.id)).unwrap().iter().any(|a| a.kind == "host" && a.value == HOST && a.in_scope));
    // The same run again adds nothing.
    assert_eq!(lab.run(&target, HEADERS).await, Outcome::Ran);
    assert_eq!(lab.sec.store.findings(Some(&target.id), Some("open"), lab.sec.now()).unwrap().len(), found.len());
    assert!(lab.r.records.kept.lock().unwrap().iter().any(|v| v["check"] == HEADERS && v["phase"] == "start"));
}

/// A name that leads to an address that is not public at the time of the run is refused, though the proof holds.
#[tokio::test]
async fn an_address_that_turned_private_is_refused_at_the_run() {
    let _ports = ports().await;
    let lab = lab(always(200, &[], b"")).await;
    let target = lab.proven().await;
    lab.r.net.resolves_to(&["10.1.2.3"]);
    let outcome = lab.run(&target, TLS).await;
    assert!(matches!(&outcome, Outcome::Failed(w) if w.contains("not public")), "{outcome:?}");
    assert_eq!(lab.asked(), 0);
}
