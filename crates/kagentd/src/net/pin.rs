//! The router's certificate is checked INSIDE the TLS handshake (docs/specs/network-guard.md section 6.3): a router certificate is
//! self-signed, so instead of a chain the SHA-256 of the leaf must equal the pinned fingerprint, and the handshake signature must be
//! made with that certificate's key. A wrong certificate ends the handshake, so no request, no Basic credential and no body reaches it.
//! With nothing pinned yet the leaf is accepted and remembered (trust on first use, for reads only: writes need a pin).

use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

use super::mikrotik::fingerprint;

#[derive(Debug)]
pub struct PinVerifier {
    /// The pinned fingerprint (`aa:bb:...`), empty while none is pinned.
    pub pin: Arc<Mutex<String>>,
    /// The fingerprint of the last certificate a handshake accepted.
    pub seen: Arc<Mutex<String>>,
    provider: Arc<CryptoProvider>,
}

impl PinVerifier {
    pub fn new(pin: Arc<Mutex<String>>, seen: Arc<Mutex<String>>) -> Self {
        Self { pin, seen, provider: Arc::new(rustls::crypto::ring::default_provider()) }
    }

    /// A client configuration that trusts only this verifier.
    pub fn client_config(self) -> rustls::ClientConfig {
        let provider = self.provider.clone();
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("TLS 1.2 and 1.3 with ring")
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(self))
            .with_no_client_auth()
    }
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, _intermediates: &[CertificateDer<'_>], _name: &ServerName<'_>, _ocsp: &[u8], _now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let fp = fingerprint(end_entity.as_ref());
        let pin = self.pin.lock().unwrap().clone();
        if !pin.is_empty() && pin != fp {
            return Err(rustls::Error::General(format!("router certificate changed (pinned {pin}, got {fp}): possible interception; nothing was sent. Re-pin in Settings -> Network if you replaced the certificate")));
        }
        *self.seen.lock().unwrap() = fp;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}
