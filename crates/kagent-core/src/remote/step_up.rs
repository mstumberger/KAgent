//! Step-up (remote.md section 9): a challenge for one request or one answer to a card, the text the phone signs for it, and the proof. Pure:
//! the daemon keeps the challenges and reads the request (`kagentd::remote::step_up`). SECURITY: a `StepUpProof` is made in one place,
//! `Challenge::proves`, after the signature was checked; nothing prints a nonce or a signature.

use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, Utc};
use ring::rand::{SecureRandom, SystemRandom};
use ring::{digest, signature};
use serde::Deserialize;

use super::pair::P256;
use super::wire::is_base64url;
use crate::audit::remote::RemoteOrigin;
use crate::permission::{ApprovalDecision, ApprovalRequest};

/// Where a request carries its Step-up.
pub const HEADER: &str = "x-kagent-step-up";
/// How long a challenge is good for.
pub const VALID: Duration = Duration::from_secs(60);
/// The longest address of a request a challenge is made for: the Gateway's limit of a request line.
const MOST_TARGET: usize = 8 * 1024;
/// `su_` and 16 hex.
const ID_CHARS: usize = 19;
/// The most characters of a signature: 72 bytes of DER in base64url.
const SIGNATURE_CHARS: usize = 96;

/// A moment on both clocks. The wall clock can be set back and the other one stands still while the machine sleeps: a challenge is over
/// when either says so.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub wall: DateTime<Utc>,
    pub steady: Instant,
}

impl Now {
    pub fn read() -> Self {
        Self { wall: Utc::now(), steady: Instant::now() }
    }
}

/// An answer that a Step-up can allow. An `answer` with words of its own is not among them: they would not be signed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Allow {
    AllowOnce,
    AllowSession,
    AllowAlways,
}

impl Allow {
    pub fn decision(self) -> ApprovalDecision {
        match self {
            Self::AllowOnce => ApprovalDecision::AllowOnce,
            Self::AllowSession => ApprovalDecision::AllowSession,
            Self::AllowAlways => ApprovalDecision::AllowAlways,
        }
    }

    pub fn label(self) -> &'static str {
        self.decision().label()
    }
}

/// What one challenge is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    Approval { request_id: String, decision: Allow },
    Request { method: String, target: String },
}

impl Subject {
    /// Whether every part fits its line of the statement: no part can hold the end of a line, and the method no space, so two subjects
    /// never give the same text.
    pub fn is_clean(&self) -> bool {
        match self {
            Self::Approval { request_id, .. } => is_card_id(request_id),
            Self::Request { method, target } => {
                ["POST", "PUT", "PATCH", "DELETE", "GET"].contains(&method.as_str()) && target.starts_with('/') && target.len() <= MOST_TARGET && target.bytes().all(|b| b.is_ascii_graphic())
            }
        }
    }
}

/// The id of a card as the daemon makes it: it stands in an address and in a line of the statement as it is.
pub fn is_card_id(id: &str) -> bool {
    (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 in hex.
pub fn sha256(bytes: &[u8]) -> String {
    hex(digest::digest(&digest::SHA256, bytes).as_ref())
}

pub fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// What a waiting card shows, as canonical JSON: the phone draws its confirmation from it, and its hash is what is signed. `None`: it
/// cannot be written down, so nobody can sign it.
pub fn content(card: &ApprovalRequest) -> Option<String> {
    let card = serde_json::to_value(card).ok()?;
    Some(crate::audit::canonical(&card)).filter(|text| !text.is_empty())
}

/// Why a Step-up is refused (remote.md section 9.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    Unknown,
    Expired,
    Mismatch,
    Signature,
}

impl Wrong {
    pub fn code(self) -> &'static str {
        match self {
            Self::Unknown => "step_up_unknown",
            Self::Expired => "step_up_expired",
            Self::Mismatch => "step_up_mismatch",
            Self::Signature => "step_up_bad_signature",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Unknown => "this confirmation is not known, or was used already",
            Self::Expired => "this confirmation came too late: confirm again",
            Self::Mismatch => "this is not what was confirmed on the phone",
            Self::Signature => "the signature of this confirmation is wrong",
        }
    }

    /// Whether it counts toward the ten failures that unpair a device (section 8.4). Being slow is no attack.
    pub fn counts(self) -> bool {
        self != Self::Expired
    }
}

/// The header of a request: the challenge and the signature.
#[derive(Clone, Copy)]
pub struct Presented<'a> {
    pub id: &'a str,
    signature: &'a str,
}

impl<'a> Presented<'a> {
    /// `<challengeId>.<signature>`. Lengths and characters are judged before anything else is done with it.
    pub fn read(header: &'a str) -> Option<Self> {
        if header.len() > ID_CHARS + 1 + SIGNATURE_CHARS {
            return None;
        }
        let (id, signature) = header.split_once('.')?;
        let is_id = id.len() == ID_CHARS && id.strip_prefix("su_").is_some_and(|h| h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        (is_id && !signature.is_empty() && is_base64url(signature, signature.len())).then_some(Self { id, signature })
    }
}

/// A question the daemon asked one device in one Remote session. No `Debug`: the nonce is in no log line.
pub struct Challenge {
    pub id: String,
    pub device: String,
    remote_session: Option<String>,
    pub subject: Subject,
    /// SHA-256 in hex of the card's `content`, or of the body.
    digest: String,
    nonce: String,
    expires: DateTime<Utc>,
    made: Instant,
}

impl Challenge {
    /// `None`: a part of the subject does not fit its line, the digest is none, or the system has no randomness.
    pub fn new(subject: Subject, digest: String, who: &RemoteOrigin, now: Now) -> Option<Self> {
        let (mut id, mut nonce) = ([0u8; 8], [0u8; 32]);
        let random = SystemRandom::new();
        random.fill(&mut id).ok()?;
        random.fill(&mut nonce).ok()?;
        Self::fixed(subject, digest, who, now, format!("su_{}", hex(&id)), hex(&nonce))
    }

    /// `new` with an id and a nonce that are given: for the test vectors of the app, which never change.
    pub fn fixed(subject: Subject, digest: String, who: &RemoteOrigin, now: Now, id: String, nonce: String) -> Option<Self> {
        if !subject.is_clean() || !is_sha256(&digest) {
            return None;
        }
        // Whole seconds, as the statement says them.
        let expires = DateTime::from_timestamp(now.wall.timestamp() + VALID.as_secs() as i64, 0)?;
        Some(Self { id, device: who.device.clone(), remote_session: who.remote_session.clone(), subject, digest, nonce, expires, made: now.steady })
    }

    pub fn expires(&self) -> DateTime<Utc> {
        self.expires
    }

    /// Made for this device, in this Remote session.
    pub fn is_for(&self, who: &RemoteOrigin) -> bool {
        self.device == who.device && self.remote_session == who.remote_session
    }

    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub fn is_over(&self, now: Now) -> bool {
        now.wall >= self.expires || now.steady.saturating_duration_since(self.made) >= VALID
    }

    /// The text that is signed (section 9.3), for the machine the reader knows himself.
    pub fn statement(&self, machine: &str) -> String {
        statement(machine, &self.device, &self.subject, &self.digest, &self.nonce, self.expires.timestamp())
    }

    /// The last steps of the check: `subject` and `digest` are those of the request that came, `key` is the Step-up key of the device's
    /// pairing. The challenge is used up, also when the answer is no.
    pub fn proves(self, machine: &str, subject: &Subject, digest: &str, key: &str, shown: Presented<'_>) -> Result<StepUpProof, Wrong> {
        if self.subject != *subject || self.digest != digest {
            return Err(Wrong::Mismatch);
        }
        // Over the text of what came, not of what was asked: were the two ever to differ, the signature would not fit.
        let said = statement(machine, &self.device, subject, digest, &self.nonce, self.expires.timestamp());
        if !is_signed(key, &said, shown.signature) {
            return Err(Wrong::Signature);
        }
        Ok(StepUpProof { device: self.device, subject: self.subject, digest: self.digest })
    }
}

/// Nine lines, each ended by `\n`, always in this order, and no part can hold an end of a line.
pub fn statement(machine: &str, device: &str, subject: &Subject, digest: &str, nonce: &str, expires: i64) -> String {
    let (kind, subject, decision) = match subject {
        Subject::Approval { request_id, decision } => ("approval", request_id.clone(), decision.label()),
        Subject::Request { method, target } => ("request", format!("{method} {target}"), "-"),
    };
    format!("KAgent Step-up v1\nmachine: {machine}\ndevice: {device}\nkind: {kind}\nsubject: {subject}\ndecision: {decision}\ndigest: {digest}\nnonce: {nonce}\nexpires: {expires}\n")
}

/// Whether `signature` (DER in base64url) is one of `text` by the P-256 key `key` (SubjectPublicKeyInfo in base64url).
fn is_signed(key: &str, text: &str, signature: &str) -> bool {
    let Ok(key) = URL_SAFE_NO_PAD.decode(key) else { return false };
    let (Some(point), Ok(signature)) = (key.strip_prefix(&P256), URL_SAFE_NO_PAD.decode(signature)) else { return false };
    signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1, point).verify(text.as_bytes(), &signature).is_ok()
}

/// A Step-up that was checked. Its fields are private and only `Challenge::proves` makes one, so whoever holds it holds a signature of the
/// owner over exactly this.
#[derive(Clone)]
pub struct StepUpProof {
    device: String,
    subject: Subject,
    digest: String,
}

impl StepUpProof {
    /// Whether it allows `card`, as it waits now, for this device with this decision.
    pub fn covers(&self, by: &RemoteOrigin, card: &ApprovalRequest, decision: &ApprovalDecision) -> bool {
        let Subject::Approval { request_id, decision: signed } = &self.subject else { return false };
        self.device == by.device && *request_id == card.request_id && signed.decision() == *decision && content(card).is_some_and(|c| sha256(c.as_bytes()) == self.digest)
    }
}

#[cfg(test)]
#[path = "tests_step_up.rs"]
mod tests;
