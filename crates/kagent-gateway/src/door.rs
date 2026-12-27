//! Who is let in (remote.md section 5.4): THE seam of the client certificate check. Pairing and the check against the device list plug a
//! `Door` in here (tickets 04 and 05). Until then the program uses `Closed`, which refuses every certificate.

use std::sync::Arc;

use rustls::client::danger::HandshakeSignatureValid;
use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{CertificateError, DigitallySignedStruct, DistinguishedName, Error, SignatureScheme};
use tokio::sync::watch;

use kagent_core::remote::wire::DeviceList;

pub trait Door: Send + Sync {
    /// The check of a client certificate, for as long as one control connection stands. `devices` is always the daemon's current list.
    fn verifier(&self, devices: watch::Receiver<DeviceList>) -> Arc<dyn ClientCertVerifier>;
}

/// Lets nobody in, whatever the list says.
#[derive(Debug)]
pub struct Closed;

impl Door for Closed {
    fn verifier(&self, _: watch::Receiver<DeviceList>) -> Arc<dyn ClientCertVerifier> {
        Arc::new(Closed)
    }
}

fn no<T>() -> Result<T, Error> {
    Err(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure))
}

impl ClientCertVerifier for Closed {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: UnixTime) -> Result<ClientCertVerified, Error> {
        no()
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        no()
    }
    fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        no()
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider().signature_verification_algorithms.supported_schemes()
    }
}
