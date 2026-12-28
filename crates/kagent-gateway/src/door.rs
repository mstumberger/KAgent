//! Who is let in (remote.md section 5.4). A certificate opens the listener when this Gateway's own device authority signed it, for client
//! authentication and in its dates, and when its key and its id are those of a device in the daemon's current list that is not revoked.
//! Anything else fails in the handshake: no HTTP code sees it.

use std::fmt;
use std::sync::Arc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use kagent_core::remote::wire::{is_device_id, DeviceList};
use kagent_core::remote::Refusal;
use rustls::client::danger::HandshakeSignatureValid;
use rustls::crypto::ring;
use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::WebPkiClientVerifier;
use rustls::{CertificateError, DigitallySignedStruct, DistinguishedName, Error, RootCertStore, SignatureScheme};
use tokio::sync::watch;

pub trait Door: Send + Sync {
    /// The check of a client certificate, for as long as one control connection stands. `devices` is always the daemon's current list.
    fn verifier(&self, devices: watch::Receiver<DeviceList>) -> Arc<dyn ClientCertVerifier>;

    /// The device this certificate stands for with this list; `None`: nobody who is let in. Asked again after the handshake and at every
    /// change of the list, so a device that is removed loses the connections it has.
    fn who(&self, cert: &CertificateDer<'_>, list: &DeviceList) -> Option<String>;
}

/// The Paired devices, by the certificates of this authority.
pub struct Paired {
    signed: Arc<dyn ClientCertVerifier>,
}

impl Paired {
    pub fn new(authority: &CertificateDer<'static>) -> Result<Self, Refusal> {
        let unusable = |why: String| Refusal::Certificate(format!("the device authority cannot be used ({why})"));
        let mut roots = RootCertStore::empty();
        roots.add(authority.clone()).map_err(|e| unusable(e.to_string()))?;
        let signed = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), Arc::new(ring::default_provider())).build().map_err(|e| unusable(e.to_string()))?;
        Ok(Self { signed })
    }
}

/// The device id a certificate names and its public key, when it is one this Gateway makes: one name and nothing beside it, for client
/// authentication.
fn claims(cert: &[u8]) -> Option<(String, String)> {
    let (rest, c) = x509_parser::parse_x509_certificate(cert).ok()?;
    let usage = c.extended_key_usage().ok()??.value;
    let mut names = c.subject().iter_attributes();
    let (name, None) = (names.next()?, names.next()) else { return None };
    let is_name = *name.attr_type() == x509_parser::oid_registry::OID_X509_COMMON_NAME;
    let id = name.as_str().ok().filter(|id| is_name && is_device_id(id))?;
    (rest.is_empty() && usage.client_auth && !c.is_ca()).then(|| (id.to_string(), URL_SAFE_NO_PAD.encode(c.public_key().raw)))
}

fn listed(cert: &CertificateDer<'_>, list: &DeviceList) -> Option<String> {
    let (id, key) = claims(cert)?;
    let paired = list.devices.iter().any(|d| d.id == id && d.tls_key == key) && !list.revoked.contains(&id);
    paired.then_some(id)
}

impl Door for Paired {
    fn verifier(&self, devices: watch::Receiver<DeviceList>) -> Arc<dyn ClientCertVerifier> {
        Arc::new(Check { signed: self.signed.clone(), devices })
    }

    fn who(&self, cert: &CertificateDer<'_>, list: &DeviceList) -> Option<String> {
        listed(cert, list)
    }
}

struct Check {
    /// The signature of the authority, the dates and the use.
    signed: Arc<dyn ClientCertVerifier>,
    devices: watch::Receiver<DeviceList>,
}

impl fmt::Debug for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Check")
    }
}

impl ClientCertVerifier for Check {
    /// A stranger is not told whose certificates are wanted.
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn verify_client_cert(&self, cert: &CertificateDer<'_>, more: &[CertificateDer<'_>], now: UnixTime) -> Result<ClientCertVerified, Error> {
        // The authority signs phones only: there is nothing in between.
        if !more.is_empty() {
            return Err(Error::InvalidCertificate(CertificateError::UnknownIssuer));
        }
        let signed = self.signed.verify_client_cert(cert, &[], now)?;
        match listed(cert, &self.devices.borrow()) {
            Some(_) => Ok(signed),
            None => Err(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)),
        }
    }

    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.3 only".into()))
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, signature: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        self.signed.verify_tls13_signature(message, cert, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.signed.supported_verify_schemes()
    }
}
