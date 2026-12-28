//! The signature of what the triggers keep on the disk (triggers.md section 2, rule 8): HMAC-SHA256 with the key of the runs
//! (`<config>/runs.secret`, which no tool can read). What another program wrote or changed starts nothing.

use kagent_core::workflow::pins::hmac_hex;
use serde::Serialize;

/// The key; none: nothing can be signed and nothing holds.
#[derive(Clone, Default)]
pub struct Seal(Option<Vec<u8>>);

pub const NO_KEY: &str = "there is no key to sign it with (runs.secret in KAgent's config folder cannot be used)";

impl Seal {
    pub fn new(key: Option<Vec<u8>>) -> Self {
        Self(key)
    }

    /// The signature of `bare` (the record without its own signature) as a `kind` that belongs to `id`.
    pub fn of<T: Serialize>(&self, kind: &str, id: &str, bare: &T) -> Option<String> {
        let mut msg = format!("kagent {kind} 1\n{id}\n").into_bytes();
        msg.extend(serde_json::to_vec(bare).ok()?);
        Some(hmac_hex(self.0.as_ref()?, &msg))
    }

    pub fn holds<T: Serialize>(&self, kind: &str, id: &str, bare: &T, mac: &str) -> bool {
        self.of(kind, id, bare).is_some_and(|want| want.len() == mac.len() && want.bytes().zip(mac.bytes()).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0)
    }
}
