//! The check `tls` (security-checks.md section 17.3): the certificate of the site and whether TLS 1.3 and 1.2 are accepted. Older
//! versions cannot be asked with the TLS library of the workspace and are said to be not checked.

use super::checks::Report;
use super::site::{Seen, Words};
use super::site_fetch::{Cert, Session, Shake, Version};

const DAY: i64 = 86_400;
const CAVEAT: &str = "Seen from this machine with the public list of trusted roots. Revocation is not looked at.";
const RENEW: &str = "Renew the certificate and check that the renewal runs by itself.";
const NAMES: &str = "Get a certificate that names this host.";
const CHAIN: &str = "Use a certificate of a public authority and send the whole chain.";

fn date(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0).unwrap_or_default().format("%Y-%m-%d").to_string()
}

fn judge(cert: &Cert, now: i64, seen: &mut Seen) {
    let said = format!("subject: {}\nissuer: {}\nvalid from {} to {}", cert.subject, cert.issuer, date(cert.not_before), date(cert.not_after));
    let left = cert.not_after - now;
    let end = match () {
        _ if left <= 0 => Some(("high", "The certificate has ended")),
        _ if left < 7 * DAY => Some(("high", "The certificate ends within 7 days")),
        _ if left < 30 * DAY => Some(("medium", "The certificate ends within 30 days")),
        _ => None,
    };
    if let Some((severity, title)) = end {
        seen.add(Words(severity, title, CAVEAT, RENEW), "cert-end", &format!("certificate ends {}", date(cert.not_after)), said.clone());
    }
    if cert.not_before > now {
        seen.add(Words("high", "The certificate is not valid yet", CAVEAT, RENEW), "cert-early", "certificate start date", said.clone());
    }
    if !cert.name_matches {
        seen.add(Words("high", "The certificate is for another name", CAVEAT, NAMES), "cert-name", "certificate names", said.clone());
    }
    if cert.self_signed {
        seen.add(Words("high", "The certificate is signed by itself", CAVEAT, CHAIN), "cert-self-signed", "certificate issuer", said);
    } else if !cert.trusted {
        seen.add(Words("high", "The certificate has no chain to a trusted root", CAVEAT, CHAIN), "cert-chain", "certificate chain", said);
    }
}

pub async fn check(session: &Session, now: i64) -> Report {
    let mut seen = Seen::new(session.host());
    let mut shakes = Vec::new();
    for version in [Version::V13, Version::V12] {
        match session.handshake(version).await {
            Ok(shake) => shakes.push(shake),
            Err(fail) => return seen.report(Some(fail.why)),
        }
    }
    let cert = shakes.iter().find_map(|s| match s {
        Shake::Accepted(cert) => Some(cert),
        Shake::Refused => None,
    });
    let Some(cert) = cert else { return seen.report(Some("no TLS handshake of version 1.3 or 1.2 completed".into())) };
    judge(cert, now, &mut seen);
    let word = |s: &Shake| if matches!(s, Shake::Refused) { "not accepted" } else { "accepted" };
    let versions = format!("TLS 1.3 {}, TLS 1.2 {}", word(&shakes[0]), word(&shakes[1]));
    if shakes[0] == Shake::Refused {
        let words = Words("low", "TLS 1.3 is not accepted", CAVEAT, "Switch TLS 1.3 on in the server.");
        seen.add(words, "tls13", "TLS 1.3", versions.clone());
    }
    seen.note = Some(format!("{versions}; old TLS versions (below 1.2): not checked"));
    seen.report(None)
}
