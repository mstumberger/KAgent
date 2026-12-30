//! `selftest` of the site checks (security-checks.md section 17.7): each check against answers built here, one set that must be found
//! and one that must not. No address is resolved and nothing is sent.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use super::checks::{self, Outcome, Report};
use super::site;
use super::site_fetch::{Cert, Net, Page, Redirect, Request, Session, Shake, Version, Wire};

const HOST: &str = "fixture.example";

/// A site with every fault, or with none of them.
struct Built {
    faulty: bool,
    now: i64,
}

#[async_trait]
impl Wire for Built {
    async fn http(&self, request: &Request<'_>) -> Result<Page, String> {
        let mut page = Page { status: 200, ..Default::default() };
        if request.plain {
            (page.status, page.redirect) = (301, Some(Redirect { https: true, host: HOST.into() }));
            return Ok(page);
        }
        if !request.markers.is_empty() {
            let body: &[u8] = if self.faulty && request.path == "/.git/HEAD" { b"ref: refs/heads/main\n" } else { b"Not Found" };
            page.status = if body.starts_with(b"ref:") { 200 } else { 404 };
            page.hits = request.markers.iter().map(|m| m(body)).collect();
        } else if !self.faulty {
            page.values = [
                ("strict-transport-security", "max-age=31536000"),
                ("content-security-policy", "default-src 'self'; frame-ancestors 'none'"),
                ("x-content-type-options", "nosniff"),
                ("referrer-policy", "no-referrer"),
            ]
            .map(|(name, value)| (name, value.to_string()))
            .to_vec();
        }
        Ok(page)
    }

    async fn handshake(&self, _version: Version) -> Result<Shake, String> {
        let ends = self.now + if self.faulty { -86_400 } else { 365 * 86_400 };
        Ok(Shake::Accepted(Cert { subject: HOST.into(), issuer: "fixture".into(), not_before: self.now - 86_400 * 30, not_after: ends, name_matches: true, self_signed: false, trusted: true }))
    }
}

async fn on(check: &str, faulty: bool) -> Report {
    let now = chrono::Utc::now().timestamp();
    let mut net = Net::daemon();
    net.limits.spacing = Duration::ZERO;
    let session = Session::over(HOST, Arc::new(net), Box::new(Built { faulty, now }));
    site::on(check, &session, now).await
}

pub async fn run(check: &str) -> String {
    let (faulty, fine) = (on(check, true).await, on(check, false).await);
    let expected = if check == checks::HEADERS { faulty.found.len() >= 5 } else { faulty.found.len() == 1 };
    let word = |ok: bool| if ok { "ok" } else { "FAILED" };
    format!("{check}: positive {}, negative {}", word(faulty.outcome == Outcome::Ran && expected), word(fine.outcome == Outcome::Ran && fine.found.is_empty()))
}
