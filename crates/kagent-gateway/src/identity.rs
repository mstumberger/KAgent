//! The Gateway's certificate, its own or the owner's, and the device certificate authority (remote.md sections 5.2 and 5.3).
//!
//! A phone pins the public key, so a key is never replaced behind the owner's back: a certificate is made again with the same key, a key
//! only when there is none. A key file that is there and cannot be read as one is a refusal.

use std::path::Path;
use std::sync::Arc;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use chrono::{DateTime, Datelike, TimeDelta, Utc};
use kagent_core::remote::Refusal;
use rand::RngCore;
use rcgen::{BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose, PublicKeyData, SerialNumber};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::sign::CertifiedKey;
use sha2::{Digest, Sha256};
use std::os::unix::fs::MetadataExt;

use crate::files::{open_plain, read_all, Folder, Unopened};

/// With less than this left a certificate is made again.
const RENEW_BEFORE: TimeDelta = TimeDelta::days(30);
const VALID_DAYS: i64 = 3652;

/// A key and its self-signed certificate in `<config>/gateway/`.
pub struct Pair {
    pub key_file: &'static str,
    pub cert_file: &'static str,
    pub common_name: &'static str,
    ca: bool,
}

pub const GATEWAY: Pair = Pair { key_file: "tls.key", cert_file: "tls.crt", common_name: "KAgent Gateway", ca: false };
pub const DEVICE_CA: Pair = Pair { key_file: "device-ca.key", cert_file: "device-ca.crt", common_name: "KAgent device CA", ca: true };

/// What the listener shows to a phone.
#[derive(Clone)]
pub struct Identity {
    pub certified: Arc<CertifiedKey>,
    /// SHA-256 of the certificate's SubjectPublicKeyInfo, base64url without padding: what the phone pins (section 5.4).
    pub fingerprint: String,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Identity({})", self.fingerprint)
    }
}

pub fn fingerprint_of(public_key_info: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(public_key_info))
}

fn unusable(why: impl Into<String>) -> Refusal {
    Refusal::Certificate(why.into())
}

/// The public key and the end of a certificate.
fn facts(cert: &[u8]) -> Option<(Vec<u8>, DateTime<Utc>)> {
    let (_, c) = x509_parser::parse_x509_certificate(cert).ok()?;
    Some((c.public_key().raw.to_vec(), DateTime::from_timestamp(c.validity().not_after.timestamp(), 0)?))
}

fn identity(chain: Vec<CertificateDer<'static>>, key: &PrivateKeyDer<'_>) -> Result<Identity, Refusal> {
    let signing = rustls::crypto::ring::sign::any_supported_type(key).map_err(|_| unusable("the key type is not supported"))?;
    let of_cert = chain.first().and_then(|c| facts(c)).map(|(spki, _)| spki);
    let of_key = signing.public_key();
    if of_cert.is_none() || of_cert.as_deref() != of_key.as_deref() {
        return Err(unusable("the key does not belong to the certificate"));
    }
    let fingerprint = fingerprint_of(&of_cert.unwrap_or_default());
    Ok(Identity { certified: Arc::new(CertifiedKey::new(chain, signing)), fingerprint })
}

/// The owner's own files (section 5.2). `None` when neither is set.
pub fn of_the_owner(cert_file: &str, key_file: &str, now: DateTime<Utc>) -> Result<Option<Identity>, Refusal> {
    match (cert_file.is_empty(), key_file.is_empty()) {
        (true, true) => return Ok(None),
        (false, false) => {}
        _ => return Err(unusable("only one of the two files is set")),
    }
    let read = |path: &str, secret: bool| {
        let cannot = || unusable(format!("{path} cannot be read"));
        let file = open_plain(Path::new(path)).map_err(|e| match e {
            Unopened::Link => unusable(format!("{path} is a link")),
            Unopened::Missing | Unopened::Unreadable => cannot(),
        })?;
        let m = file.metadata().map_err(|_| cannot())?;
        if !m.is_file() {
            return Err(cannot());
        }
        if secret && m.mode() & 0o077 != 0 {
            return Err(unusable("the key file is readable by others"));
        }
        read_all(file).map_err(|_| cannot())
    };
    let chain = read(cert_file, false)?;
    let key = read(key_file, true)?;
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&chain).collect::<Result<_, _>>().unwrap_or_default();
    let ends = chain.first().and_then(|c| facts(c)).map(|(_, ends)| ends).ok_or_else(|| unusable(format!("{cert_file} holds no certificate")))?;
    let key = PrivateKeyDer::from_pem_slice(&key).map_err(|_| unusable(format!("{key_file} holds no private key")))?;
    let id = identity(chain, &key)?;
    if ends <= now {
        return Err(unusable("the certificate has expired"));
    }
    Ok(Some(id))
}

/// What is there of a pair; nothing was written yet.
pub struct Found {
    pair: &'static Pair,
    key: Option<KeyPair>,
    /// The certificate, when it is of this key and lasts long enough.
    cert: Option<CertificateDer<'static>>,
}

/// Read a pair of the Gateway's own.
pub fn look(folder: &Folder, pair: &'static Pair, now: DateTime<Utc>) -> Result<Found, Refusal> {
    let Some(text) = folder.read(pair.key_file)? else {
        return Ok(Found { pair, key: None, cert: None });
    };
    let key = PrivatePkcs8KeyDer::from_pem_slice(&text)
        .ok()
        .and_then(|der| KeyPair::from_pkcs8_der_and_sign_algo(&der, &rcgen::PKCS_ECDSA_P256_SHA256).ok())
        .ok_or_else(|| unusable(format!("{} is damaged: put it back, or delete it and pair every phone again", folder.of(pair.key_file).display())))?;
    let cert = folder.read(pair.cert_file)?.and_then(|text| CertificateDer::from_pem_slice(&text).ok()).filter(|cert| {
        // A certificate that is damaged, of another key or about to end is made again.
        facts(cert).is_some_and(|(spki, ends)| spki == key.subject_public_key_info() && ends - now >= RENEW_BEFORE)
    });
    Ok(Found { pair, key: Some(key), cert })
}

impl Found {
    /// Make and write what is missing: the key first, then its certificate.
    pub fn settle(self, folder: &Folder, now: DateTime<Utc>) -> Result<(KeyPair, CertificateDer<'static>), Refusal> {
        let cannot = |_| unusable(format!("{} cannot be made", self.pair.cert_file));
        let key = match self.key {
            Some(k) => k,
            None => {
                let k = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(cannot)?;
                folder.write(self.pair.key_file, pem("PRIVATE KEY", k.serialized_der()).as_bytes())?;
                tracing::info!("made a new key: {} (a phone paired with an older one must be paired again)", self.pair.key_file);
                k
            }
        };
        let cert = match self.cert {
            Some(c) => c,
            None => {
                let c = own_params(self.pair, now).self_signed(&key).map_err(cannot)?.der().clone();
                folder.write(self.pair.cert_file, pem("CERTIFICATE", &c).as_bytes())?;
                tracing::info!("made a certificate: {}", self.pair.cert_file);
                c
            }
        };
        Ok((key, cert))
    }
}

/// What the listener shows, of the Gateway's own pair.
pub fn of_pair(key: &KeyPair, cert: CertificateDer<'static>) -> Result<Identity, Refusal> {
    identity(vec![cert], &PrivatePkcs8KeyDer::from(key.serialized_der()).into())
}

/// A certificate of this name: from the start of today, for 10 years, with a random 128-bit serial.
pub(crate) fn params(common_name: &str, now: DateTime<Utc>) -> CertificateParams {
    let day = |t: DateTime<Utc>| rcgen::date_time_ymd(t.year(), t.month() as u8, t.day() as u8);
    let mut p = CertificateParams::default();
    p.not_before = day(now);
    p.not_after = day(now + TimeDelta::days(VALID_DAYS));
    let mut serial = [0u8; 16];
    rand::rng().fill_bytes(&mut serial);
    serial[0] = serial[0] & 0x7f | 0x40; // positive, and always 16 bytes
    p.serial_number = Some(SerialNumber::from_slice(&serial));
    p.distinguished_name = DistinguishedName::new();
    p.distinguished_name.push(DnType::CommonName, common_name);
    p
}

/// The certificate of one of the Gateway's own pairs.
fn own_params(pair: &Pair, now: DateTime<Utc>) -> CertificateParams {
    let mut p = params(pair.common_name, now);
    if pair.ca {
        // It signs the certificates of phones and no further authority.
        p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        p.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    } else {
        p.is_ca = IsCa::ExplicitNoCa;
        p.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    }
    p
}

/// The SubjectPublicKeyInfo of a certificate.
pub(crate) fn public_key_of(cert: &[u8]) -> Option<Vec<u8>> {
    facts(cert).map(|(key, _)| key)
}

pub(crate) fn pem(label: &str, der: &[u8]) -> String {
    let text = STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for line in text.as_bytes().chunks(64) {
        out.extend(line.iter().map(|b| char::from(*b)));
        out.push('\n');
    }
    out + &format!("-----END {label}-----\n")
}
