//! The certificate a handshake of `site_fetch` was shown (security-checks.md section 17.3): read from its bytes and judged here. It
//! opens no connection.

use std::sync::Arc;
use std::time::Duration;

use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::client::{verify_server_cert_signed_by_trust_anchor, verify_server_name};
use tokio_rustls::rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::server::ParsedCertificate;
use tokio_rustls::rustls::{self, DigitallySignedStruct, RootCertStore, SignatureScheme};

use super::site_fetch::Cert;
use crate::net::guard::clean;

/// The facts of the chain `chain` shown for `name`, judged against `roots` at `now`. Every word of it is cleaned (R5).
pub fn read(chain: &[CertificateDer<'_>], name: &ServerName<'_>, roots: RootCertStore, now: i64, provider: &CryptoProvider) -> Result<Cert, String> {
    const BAD: &str = "the certificate cannot be read";
    let (leaf, others) = chain.split_first().ok_or("the site showed no certificate")?;
    let (_, x509) = x509_parser::parse_x509_certificate(leaf).map_err(|_| BAD)?;
    let parsed = ParsedCertificate::try_from(leaf).map_err(|_| BAD)?;
    let (not_before, not_after) = (x509.validity().not_before.timestamp(), x509.validity().not_after.timestamp());
    // Judged at a time the certificate itself is valid, so an ended one is named once, as ended.
    let when = now.max(not_before).min(not_after).max(0);
    let when = UnixTime::since_unix_epoch(Duration::from_secs(when as u64));
    Ok(Cert {
        subject: clean::line(&x509.subject().to_string(), clean::OTHER),
        issuer: clean::line(&x509.issuer().to_string(), clean::OTHER),
        not_before,
        not_after,
        name_matches: verify_server_name(&parsed, name).is_ok(),
        self_signed: x509.subject().as_raw() == x509.issuer().as_raw(),
        trusted: verify_server_cert_signed_by_trust_anchor(&parsed, &roots, others, when, provider.signature_verification_algorithms.all).is_ok(),
    })
}

/// Accepts any chain so that it can be read; the signatures of the handshake are still checked.
#[derive(Debug)]
pub struct Take(pub Arc<CryptoProvider>);

impl ServerCertVerifier for Take {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
