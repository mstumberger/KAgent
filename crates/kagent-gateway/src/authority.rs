//! The device certificate authority (remote.md section 5.3): it signs the certificate of a phone that was paired, for exactly the public
//! key the daemon wrote down, and nothing else. The phone sends its bare public key; there is no certificate request to read.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, Utc};
use rcgen::{ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose, PublicKeyData, SignatureAlgorithm};
use rustls::pki_types::CertificateDer;

use crate::identity::{params, pem, public_key_of, DEVICE_CA};

pub struct Authority {
    key: KeyPair,
    /// Its own certificate: what a phone's certificate must be signed by.
    pub cert: CertificateDer<'static>,
}

/// Neither key nor certificate in a log line.
impl std::fmt::Debug for Authority {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Authority")
    }
}

/// The bytes before the point in a P-256 SubjectPublicKeyInfo.
const INFO: usize = 26;

/// A phone's public key: the uncompressed point.
struct Phone(Vec<u8>);

impl PublicKeyData for Phone {
    fn der_bytes(&self) -> &[u8] {
        &self.0
    }
    fn algorithm(&self) -> &'static SignatureAlgorithm {
        &rcgen::PKCS_ECDSA_P256_SHA256
    }
}

impl Authority {
    pub fn new(key: KeyPair, cert: CertificateDer<'static>) -> Self {
        Self { key, cert }
    }

    /// The certificate of the device `id` for `device_key` (base64url of its SubjectPublicKeyInfo). `None`: it cannot be made.
    pub fn certify(&self, id: &str, device_key: &str, now: DateTime<Utc>) -> Option<CertificateDer<'static>> {
        let info = URL_SAFE_NO_PAD.decode(device_key).ok()?;
        let mut p = params(id, now);
        p.is_ca = IsCa::ExplicitNoCa;
        p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        let issuer = Issuer::new(params(DEVICE_CA.common_name, now), &self.key);
        let cert = p.signed_by(&Phone(info.get(INFO..)?.to_vec()), &issuer).ok()?.der().clone();
        // The whole key and not only its point: a key of another kind would come out as another one.
        (public_key_of(&cert)? == info).then_some(cert)
    }
}

pub fn as_pem(cert: &CertificateDer<'_>) -> String {
    pem("CERTIFICATE", cert)
}
