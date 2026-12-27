//! The cryptography of a pairing (remote.md section 7.3 step 6): the phone's two public keys, the proof of the code and the signatures.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use kagent_core::remote::pair::PairRequest;
use ring::{agreement, hmac, rand, signature};

/// The first 26 of the 91 bytes of a P-256 SubjectPublicKeyInfo; the uncompressed point follows.
pub(super) const P256: [u8; 26] = [0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00];

/// Why a phone's request proves nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    Shape(&'static str),
    Proof,
    Signature,
}

/// The point of a P-256 public key that lies on the curve.
fn point(key: &str) -> Option<Vec<u8>> {
    let point = URL_SAFE_NO_PAD.decode(key).ok()?.strip_prefix(&P256)?.to_vec();
    // An agreement with a throwaway key: `ring` refuses a point that is not on the curve, and has no other call that says only that.
    let own = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rand::SystemRandom::new()).ok()?;
    let theirs = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &point);
    agreement::agree_ephemeral(own, &theirs, |_| ()).ok()?;
    Some(point)
}

fn signed(key: &[u8], statement: &str, sig: &str) -> bool {
    let Ok(sig) = URL_SAFE_NO_PAD.decode(sig) else { return false };
    signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1, key).verify(statement.as_bytes(), &sig).is_ok()
}

/// Everything of a request that needs no list: the shapes, then the proof over a statement made here, then both signatures.
pub fn check(request: &PairRequest, code: &str, machine: &str, fingerprint: &str) -> Result<(), Wrong> {
    request.shape().map_err(Wrong::Shape)?;
    let keys = (point(&request.device_key), point(&request.step_up_key));
    let (Some(device), Some(step_up)) = keys else { return Err(Wrong::Shape("a key is not a P-256 public key")) };
    let proof = URL_SAFE_NO_PAD.decode(&request.proof).map_err(|_| Wrong::Shape("the proof is malformed"))?;
    let statement = request.statement(machine, fingerprint);
    // `ring` compares in constant time.
    hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256, code.as_bytes()), statement.as_bytes(), &proof).map_err(|_| Wrong::Proof)?;
    if !signed(&device, &statement, &request.device_sig) || !signed(&step_up, &statement, &request.step_up_sig) {
        return Err(Wrong::Signature);
    }
    Ok(())
}
