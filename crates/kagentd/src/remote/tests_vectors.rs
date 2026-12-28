//! The test vectors of a pairing and of a Step-up (`tests_vectors_step_up.rs`) for the app (`docs/specs/remote-vectors.json`, described in remote-app.md section 3.3): what the daemon
//! makes and accepts, from inputs that never change. Every field but the signatures is made again here and compared; ECDSA takes a
//! random number each time, so the signatures of the file are checked instead.
//!
//! After a change of the protocol: `KAGENT_WRITE_VECTORS=1 cargo test -p kagentd remote::tests_vectors` writes the file, and the app
//! changes with it.

use std::path::PathBuf;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use kagent_core::remote::pair::{PairRequest, P256};
use kagent_core::remote::{Around, Listen, Mode, SourceRule};
use ring::hmac;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};

use super::pairing::{fields, payload};
use super::proof;
use super::*;

/// TEST KEYS, made for this file and public with it: PKCS#8, as Android's `KeyFactory` reads them. No device has them.
pub const DEVICE_KEY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgsvIM0lWo9xtLA-m0dllVQk1oOcRCsqhBzRbcJErnSY-hRANCAAT8ip7KqP62RQsZZNbtN1s3JQ2DobcFhtb8i-2bywEY-hTyRq7vrVhfRjxM75z0hdAdfyLz-iwzUgQoBteb7GfL";
pub const STEP_UP_KEY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgKFXcKJSA5KoKma5gHMhkWfKWQgkSVwme9uC5yv_NupWhRANCAAQah_EBzuMLo2qfCCQzEvV7B-2QXm3Ud4n3mt_InttjbzBy6X31Yn0uvoAoO3ozyCGoElzgtcQdz5bJ23TLVH8J";
pub const MACHINE: &str = "m_0123456789abcdef";
const FINGERPRINT: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";
const CODE: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
/// Not ASCII only: the statement is UTF-8.
const NAME: &str = "Pixel 9 \u{17e}";
const HOST: &str = "tower";
const ENDS: i64 = 1_798_761_600;

fn file() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/specs/remote-vectors.json"))
}

pub fn key(pkcs8: &str) -> EcdsaKeyPair {
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &URL_SAFE_NO_PAD.decode(pkcs8).unwrap(), &SystemRandom::new()).unwrap()
}

pub fn public(key: &EcdsaKeyPair) -> String {
    URL_SAFE_NO_PAD.encode([&P256[..], key.public_key().as_ref()].concat())
}

/// The whole file, with these signatures.
fn vectors(device_sig: &str, step_up_sig: &str, step_up: Value) -> (Value, PairRequest) {
    let address = "192.0.2.10".parse().unwrap();
    let sources = SourceRule { mode: Mode::Lan, around: Around { under_kagent_home: false, daemon_port: 7878 } };
    let listen = Listen { mode: Mode::Lan, address, port: 7443, advertise: "192.0.2.10".into(), pairing: Some(address), pairing_port: 7444, sources };
    let qr = payload(fields(&listen, address, FINGERPRINT, CODE, MACHINE, ENDS), HOST);
    let mut r = PairRequest { v: 1, name: NAME.into(), device_key: public(&key(DEVICE_KEY)), step_up_key: public(&key(STEP_UP_KEY)), proof: String::new(), device_sig: device_sig.into(), step_up_sig: step_up_sig.into() };
    let statement = r.statement(MACHINE, FINGERPRINT);
    r.proof = URL_SAFE_NO_PAD.encode(hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, CODE.as_bytes()), statement.as_bytes()));
    let all = json!({
        "about": "Test vectors of a pairing and a Step-up with KAgent (docs/specs/remote-app.md section 3.3). Written by the test remote::tests_vectors of kagentd. The two private keys are TEST KEYS: public, and never a device's.",
        "inputs": {
            "machine": MACHINE, "fingerprint": FINGERPRINT, "code": CODE, "name": NAME,
            "testOnlyDevicePrivateKeyPkcs8": DEVICE_KEY, "testOnlyStepUpPrivateKeyPkcs8": STEP_UP_KEY,
        },
        "qrPayload": qr,
        "statement": statement,
        "request": r,
        "stepUp": step_up,
    });
    (all, r)
}

pub fn on_disk() -> Value {
    serde_json::from_slice(&std::fs::read(file()).unwrap()).unwrap()
}

#[test]
fn the_file_says_what_the_daemon_makes_and_accepts() {
    if std::env::var_os("KAGENT_WRITE_VECTORS").is_some() {
        let statement = vectors("", "", Value::Null).0["statement"].as_str().unwrap().to_string();
        let sign = |k: &str| URL_SAFE_NO_PAD.encode(key(k).sign(&SystemRandom::new(), statement.as_bytes()).unwrap());
        let made = vectors(&sign(DEVICE_KEY), &sign(STEP_UP_KEY), super::tests_vectors_step_up::made()).0;
        std::fs::write(file(), serde_json::to_string_pretty(&made).unwrap() + "\n").unwrap();
    }
    let have = on_disk();
    let sig = |name: &str| have["request"][name].as_str().unwrap().to_string();
    let (want, request) = vectors(&sig("deviceSig"), &sig("stepUpSig"), super::tests_vectors_step_up::again(&have["stepUp"]));
    assert_eq!(have, want, "the file and the code disagree: the head of tests_vectors.rs says how it is written again");
    assert_eq!(proof::check(&request, CODE, MACHINE, FINGERPRINT), Ok(()), "the daemon accepts this request, signatures too");
    let other = PairRequest { device_sig: request.step_up_sig.clone(), step_up_sig: request.device_sig.clone(), ..request };
    assert_eq!(proof::check(&other, CODE, MACHINE, FINGERPRINT), Err(proof::Wrong::Signature), "each key signs for itself");
}
