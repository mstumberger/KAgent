//! What a phone sends to be paired, and the statement it proves (remote.md section 7.3). The Gateway judges the shape only; the daemon
//! judges everything.

use serde::{Deserialize, Serialize};

use super::one_line;
use super::wire::is_base64url;

/// The most bytes of a pairing request.
pub const MOST_REQUEST: usize = 8 * 1024;
/// How long a pairing code lives, and so how long the pairing listener is open.
pub const CODE_SECS: i64 = 120;
/// The characters of a P-256 public key: 91 bytes of SubjectPublicKeyInfo in base64url.
pub const KEY_CHARS: usize = 122;
/// The first 26 of those 91 bytes; the uncompressed point follows.
pub const P256: [u8; 26] = [0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00];
/// The characters of a proof: 32 bytes of HMAC-SHA256.
pub const PROOF_CHARS: usize = 43;
/// The most characters of a name.
pub const NAME_CHARS: usize = 40;
/// Where the Gateway names the address a phone paired from, for the audit log.
pub const SOURCE_HEADER: &str = "x-kagent-source";

/// The body of `POST /pair` at the Gateway and of `POST /api/gateway/pair` at the daemon.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PairRequest {
    pub v: u32,
    pub name: String,
    pub device_key: String,
    pub step_up_key: String,
    /// HMAC-SHA256 of the statement with the pairing code as the key. The code itself is in no request.
    pub proof: String,
    /// ECDSA P-256 with SHA-256 over the statement, ASN.1 DER as Android's `Signature` gives it.
    pub device_sig: String,
    pub step_up_sig: String,
}

/// The proof and the signatures are in no log line.
impl std::fmt::Debug for PairRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PairRequest({})", one_line(&self.name))
    }
}

impl PairRequest {
    /// Sizes and characters, nothing else.
    pub fn shape(&self) -> Result<(), &'static str> {
        // A DER signature of P-256 has 8 to 72 bytes.
        let signature = |s: &str| (11..=96).contains(&s.len()) && is_base64url(s, s.len());
        if self.v != 1 {
            Err("another version of pairing")
        } else if !is_clean_name(&self.name) {
            Err("the name has 1 to 40 characters and no control characters")
        } else if !is_base64url(&self.device_key, KEY_CHARS) || !is_base64url(&self.step_up_key, KEY_CHARS) {
            Err("a key is not a P-256 public key")
        } else if self.device_key == self.step_up_key {
            Err("the two keys are the same")
        } else if !is_base64url(&self.proof, PROOF_CHARS) {
            Err("the proof is malformed")
        } else if !signature(&self.device_sig) || !signature(&self.step_up_sig) {
            Err("a signature is malformed")
        } else {
            Ok(())
        }
    }

    /// The text that is proved and signed, for the machine and the fingerprint the reader knows himself.
    pub fn statement(&self, machine: &str, fingerprint: &str) -> String {
        format!(
            "KAgent pairing v1\nmachine: {machine}\nfingerprint: {fingerprint}\nname: {}\ndeviceKey: {}\nstepUpKey: {}\n",
            self.name, self.device_key, self.step_up_key
        )
    }
}

/// A name that is shown as it is: no control or direction characters, no space around it.
fn is_clean_name(name: &str) -> bool {
    (1..=NAME_CHARS).contains(&name.chars().count()) && one_line(name) == name && name.trim() == name
}

/// What the daemon answers when a phone is paired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Paired {
    pub device_id: String,
    pub name: String,
    /// The machine's id, for the Gateway's answer to the phone.
    pub machine: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    type Change = fn(&mut PairRequest);

    fn good() -> PairRequest {
        PairRequest { v: 1, name: "Pixel 9".into(), device_key: "A".repeat(KEY_CHARS), step_up_key: "B".repeat(KEY_CHARS), proof: "C".repeat(PROOF_CHARS), device_sig: "D".repeat(95), step_up_sig: "E".repeat(94) }
    }

    #[test]
    fn the_statement_is_the_text_of_the_spec() {
        let want = format!("KAgent pairing v1\nmachine: m_0123456789abcdef\nfingerprint: FP\nname: Pixel 9\ndeviceKey: {}\nstepUpKey: {}\n", "A".repeat(122), "B".repeat(122));
        assert_eq!(good().statement("m_0123456789abcdef", "FP"), want);
    }

    #[test]
    fn every_field_is_judged() {
        assert_eq!(good().shape(), Ok(()));
        let bad: [(&str, Change); 15] = [
            ("version", |r| r.v = 2),
            ("no name", |r| r.name = String::new()),
            ("a long name", |r| r.name = "x".repeat(41)),
            ("a line in the name", |r| r.name = "a\ndeviceKey: x".into()),
            ("a direction mark", |r| r.name = "a\u{202e}b".into()),
            ("a space at the end", |r| r.name = "a ".into()),
            ("a short key", |r| {
                r.device_key.pop();
            }),
            ("a long key", |r| r.step_up_key.push('B')),
            ("another alphabet", |r| r.device_key = "+".repeat(KEY_CHARS)),
            ("one key twice", |r| r.step_up_key = r.device_key.clone()),
            ("a short proof", |r| {
                r.proof.pop();
            }),
            ("no signature", |r| r.device_sig = String::new()),
            ("a long signature", |r| r.step_up_sig = "E".repeat(97)),
            ("padding", |r| r.device_sig = "D".repeat(94) + "=="),
            ("a line in a key", |r| r.device_key = "A".repeat(121) + "\n"),
        ];
        for (what, change) in bad {
            let mut r = good();
            change(&mut r);
            assert!(r.shape().is_err(), "{what}");
        }
        assert!(PairRequest { name: "ž".repeat(40), ..good() }.shape().is_ok(), "characters, not bytes");
    }

    #[test]
    fn a_request_shows_nothing_but_its_name() {
        assert_eq!(format!("{:?}", good()), "PairRequest(Pixel 9)");
        let mut v = serde_json::to_value(good()).unwrap();
        v["code"] = "x".into();
        assert!(serde_json::from_value::<PairRequest>(v).is_err(), "an unknown field");
    }
}
