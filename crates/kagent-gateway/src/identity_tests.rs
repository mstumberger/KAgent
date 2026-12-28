use std::os::unix::fs::{symlink, MetadataExt};
use std::path::PathBuf;

use chrono::{TimeDelta, Utc};
use kagent_core::remote::Refusal;
use rcgen::{CertificateParams, KeyPair, PublicKeyData, SignatureAlgorithm};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use serde_json::json;
use x509_parser::prelude::*;

use crate::identity::{fingerprint_of, pem};
use crate::test_rig::{set_mode, write_mode, Rig};

fn lan() -> Rig {
    Rig::new(json!({"mode": "lan", "address": "127.0.0.1"}))
}

fn der(rig: &Rig, name: &str) -> CertificateDer<'static> {
    CertificateDer::from_pem_slice(rig.text(name).as_bytes()).unwrap()
}

#[test]
fn the_first_start_makes_what_the_spec_says() {
    let rig = lan();
    let ready = rig.prepare().unwrap();
    assert_eq!(rig.names(), ["device-ca.crt", "device-ca.key", "gateway-key.secret", "tls.crt", "tls.key"], "and no temporary file");
    for name in rig.names() {
        assert_eq!(std::fs::metadata(rig.gateway().join(&name)).unwrap().mode() & 0o777, 0o600, "{name}");
    }
    for (name, cn, ca) in [("tls.crt", "CN=KAgent Gateway", false), ("device-ca.crt", "CN=KAgent device CA", true)] {
        let bytes = der(&rig, name);
        let (_, c) = parse_x509_certificate(&bytes).unwrap();
        assert_eq!((c.subject().to_string().as_str(), c.issuer().to_string().as_str()), (cn, cn));
        assert_eq!(c.is_ca(), ca, "{name}");
        assert_eq!(c.raw_serial().len(), 16, "128 bits");
        let years = c.validity().not_after.timestamp() - c.validity().not_before.timestamp();
        assert_eq!(years / 86400, 3652, "10 years");
        assert!(c.validity().is_valid());
        // P-256: the curve is the parameter of the algorithm.
        assert_eq!(c.public_key().algorithm.parameters.as_ref().unwrap().as_oid().unwrap().to_id_string(), "1.2.840.10045.3.1.7");
        let usage = c.key_usage().unwrap().unwrap().value;
        assert_eq!((usage.key_cert_sign(), usage.digital_signature()), (ca, !ca), "{name}");
    }
    let bytes = der(&rig, "tls.crt");
    let (_, c) = parse_x509_certificate(&bytes).unwrap();
    assert_eq!(ready.identity.fingerprint, fingerprint_of(c.public_key().raw));
    assert_eq!(ready.identity.fingerprint.len(), 43);
}

#[test]
fn the_second_start_keeps_every_byte() {
    let rig = lan();
    let first = rig.prepare().unwrap().identity.fingerprint;
    let before: Vec<String> = rig.names().iter().map(|n| rig.text(n)).collect();
    assert_eq!(rig.prepare().unwrap().identity.fingerprint, first);
    assert_eq!(rig.names().iter().map(|n| rig.text(n)).collect::<Vec<_>>(), before);
}

#[test]
fn a_certificate_near_its_end_is_made_again_with_the_same_key() {
    let rig = lan();
    let first = rig.prepare().unwrap().identity.fingerprint;
    let (key, crt, ca_key, ca_crt) = (rig.text("tls.key"), rig.text("tls.crt"), rig.text("device-ca.key"), rig.text("device-ca.crt"));
    // The certificate ends at the start of a day, so the 30 days are counted from there.
    let ends = parse_x509_certificate(&der(&rig, "tls.crt")).unwrap().1.validity().not_after.timestamp();
    let ends = chrono::DateTime::from_timestamp(ends, 0).unwrap();
    rig.prepare_at(ends - TimeDelta::days(30)).unwrap();
    assert_eq!(rig.text("tls.crt"), crt, "30 days left: kept");
    let again = rig.prepare_at(ends - TimeDelta::days(30) + TimeDelta::seconds(1)).unwrap();
    assert_eq!(again.identity.fingerprint, first, "every phone still knows it");
    assert_eq!((rig.text("tls.key"), rig.text("device-ca.key")), (key, ca_key));
    assert_ne!(rig.text("tls.crt"), crt);
    assert_ne!(rig.text("device-ca.crt"), ca_crt);
}

#[test]
fn what_is_lost_or_damaged() {
    let rig = lan();
    let first = rig.prepare().unwrap().identity.fingerprint;
    // A certificate that is gone, damaged or of another key: made again, the key stays.
    let other = lan();
    other.prepare().unwrap();
    std::fs::remove_file(rig.gateway().join("tls.crt")).unwrap();
    assert_eq!(rig.prepare().unwrap().identity.fingerprint, first);
    for bad in ["", "nonsense", &pem("CERTIFICATE", b"nonsense"), &other.text("tls.crt")] {
        rig.private("tls.crt", bad);
        assert_eq!(rig.prepare().unwrap().identity.fingerprint, first);
        assert_ne!(rig.text("tls.crt"), bad);
    }
    // A damaged key is never replaced on its own: that would unpair every phone.
    let key = rig.text("tls.key");
    for name in ["tls.key", "device-ca.key"] {
        let good = rig.text(name);
        for bad in [String::new(), "nonsense".into(), pem("PRIVATE KEY", b"nonsense"), good[..good.len() / 2].into()] {
            rig.private(name, &bad);
            let r = rig.prepare().unwrap_err();
            assert_eq!(r.status(), 20, "{r}");
            assert!(r.to_string().contains(&format!("{name} is damaged")), "{r}");
            assert_eq!(rig.text(name), bad, "left as it is");
        }
        rig.private(name, &good);
    }
    assert_eq!(rig.text("tls.key"), key);
    // A key that is gone means a new one.
    std::fs::remove_file(rig.gateway().join("tls.key")).unwrap();
    assert_ne!(rig.prepare().unwrap().identity.fingerprint, first);
}

/// A pair as the owner would bring it, valid from yesterday for `days`.
struct Theirs {
    dir: tempfile::TempDir,
}

impl Theirs {
    fn new(algorithm: &'static SignatureAlgorithm, days: i64) -> (Self, String) {
        let key = KeyPair::generate_for(algorithm).unwrap();
        let mut p = CertificateParams::new(vec!["home.example".to_string()]).unwrap();
        let day = |t: chrono::DateTime<Utc>| {
            use chrono::Datelike;
            rcgen::date_time_ymd(t.year(), t.month() as u8, t.day() as u8)
        };
        p.not_before = day(Utc::now() - TimeDelta::days(100));
        p.not_after = day(Utc::now() + TimeDelta::days(days));
        let cert = p.self_signed(&key).unwrap();
        let t = Self { dir: tempfile::tempdir().unwrap() };
        write_mode(&t.cert(), &pem("CERTIFICATE", cert.der()), 0o644);
        write_mode(&t.key(), &pem("PRIVATE KEY", key.serialized_der()), 0o600);
        (t, fingerprint_of(&key.subject_public_key_info()))
    }
    fn cert(&self) -> PathBuf {
        self.dir.path().join("cert.pem")
    }
    fn key(&self) -> PathBuf {
        self.dir.path().join("key.pem")
    }
    fn rig(&self) -> Rig {
        Rig::new(json!({"mode": "lan", "address": "127.0.0.1", "certFile": self.cert(), "keyFile": self.key()}))
    }
}

fn refused(rig: &Rig, why: &str) {
    assert_eq!(rig.prepare().unwrap_err(), Refusal::Certificate(why.into()));
    assert_eq!(rig.names(), ["gateway-key.secret"], "nothing was made instead");
}

#[test]
fn the_owners_certificate_of_every_kind_that_is_taken() {
    for algorithm in [&rcgen::PKCS_ECDSA_P256_SHA256, &rcgen::PKCS_ECDSA_P384_SHA384, &rcgen::PKCS_ED25519] {
        let (t, fingerprint) = Theirs::new(algorithm, 10);
        let rig = t.rig();
        assert_eq!(rig.prepare().unwrap().identity.fingerprint, fingerprint, "{algorithm:?}: few days left is the owner's matter");
        assert_eq!(rig.names(), ["device-ca.crt", "device-ca.key", "gateway-key.secret"], "no certificate of its own");
    }
    let t = fixture("rsa2048");
    t.rig().prepare().unwrap();
}

/// Self-signed pairs made with openssl for these tests (rcgen with ring makes no RSA and no P-521 key); used nowhere else.
fn fixture(name: &str) -> Theirs {
    let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let read = |end: &str| std::fs::read_to_string(from.join(format!("{name}.{end}"))).unwrap();
    let t = Theirs { dir: tempfile::tempdir().unwrap() };
    write_mode(&t.cert(), &read("crt"), 0o644);
    write_mode(&t.key(), &read("key"), 0o600);
    t
}

#[test]
fn the_owners_files_are_refused_with_the_reason() {
    let (t, _) = Theirs::new(&rcgen::PKCS_ECDSA_P256_SHA256, 10);
    let (cert, key) = (t.cert(), t.key());
    let rig = t.rig();
    for one in ["certFile", "keyFile"] {
        rig.settings(json!({"mode": "lan", "address": "127.0.0.1", one: cert}));
        refused(&rig, "only one of the two files is set");
    }
    let rig = t.rig();
    for mode in [0o640, 0o604, 0o644] {
        set_mode(&key, mode);
        refused(&rig, "the key file is readable by others");
    }
    set_mode(&key, 0o600);

    let away = t.dir.path().join("away");
    for file in [&cert, &key] {
        std::fs::rename(file, &away).unwrap();
        refused(&rig, &format!("{} cannot be read", file.display()));
        symlink(&away, file).unwrap();
        refused(&rig, &format!("{} is a link", file.display()));
        std::fs::remove_file(file).unwrap();
        std::fs::create_dir(file).unwrap();
        refused(&rig, &format!("{} cannot be read", file.display()));
        std::fs::remove_dir(file).unwrap();
        std::fs::rename(&away, file).unwrap();
    }

    let (good_cert, good_key) = (std::fs::read_to_string(&cert).unwrap(), std::fs::read_to_string(&key).unwrap());
    for bad in ["", "nonsense", &good_key, &pem("CERTIFICATE", b"nonsense")] {
        write_mode(&cert, bad, 0o644);
        refused(&rig, &format!("{} holds no certificate", cert.display()));
    }
    write_mode(&cert, &good_cert, 0o644);
    write_mode(&key, &good_cert, 0o600);
    refused(&rig, &format!("{} holds no private key", key.display()));

    let (other, _) = Theirs::new(&rcgen::PKCS_ECDSA_P256_SHA256, 10);
    write_mode(&key, &std::fs::read_to_string(other.key()).unwrap(), 0o600);
    refused(&rig, "the key does not belong to the certificate");
    write_mode(&key, &good_key, 0o600);
    rig.prepare().unwrap();

    refused(&Theirs::new(&rcgen::PKCS_ECDSA_P256_SHA256, -1).0.rig(), "the certificate has expired");
    for name in ["rsa1024", "p521"] {
        refused(&fixture(name).rig(), "the key type is not supported");
    }
}
