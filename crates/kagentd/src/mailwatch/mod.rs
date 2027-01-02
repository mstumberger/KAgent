//! The mailbox watch (mail-watch.md, security work): a proven message of an allowed sender is claimed for a reader. Anyone can send mail
//! to the owner's address, so a message is data: it is checked before anything reads its body, and it never chooses a watch, a model or
//! a tool. KAgent opens the mailbox read-only and never sends, deletes or marks a message.
//!
//! Here: the watch, its store, the connection, the checks, the claim and the decisions (M1); the reader, the owner's routes, the password,
//! Check and Read now (M2); the reader's tools (M3); on and off by itself and one reading at a time.

pub mod again;
pub mod authres;
pub mod check;
pub mod claim;
pub mod gate;
pub mod http;
pub mod imap;
pub mod log;
pub mod look;
pub mod message;
pub mod reader;
pub mod reader_live;
pub mod reader_tools;
pub mod reading;
pub mod run;
pub mod service;
pub mod state;
pub mod store;
pub mod switch;
pub mod wire;

#[cfg(test)]
mod tests;

use kagent_core::workflow::definition::{valid_model_ref, valid_name};
use serde::{Deserialize, Serialize};

pub const MAX_WATCHES: usize = 5;
pub const MAX_SENDERS: usize = 20;
const MAX_WHAT: usize = 4000;
const MAX_ADDRESS: usize = 254;

/// The tools a sender can be given (mail-watch.md section 7). The table itself is the reader's; here only the names are checked.
pub const TOOLS: [&str; 6] = ["ticket_add", "reminder_add", "memory_propose", "calendar_read", "tickets_read", "memory_read"];

/// One watch as `<config>/mail-watch.json` holds it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Watch {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub account: Account,
    pub senders: Vec<Sender>,
    pub auth: Auth,
    /// The owner's instruction to the reader.
    pub what: String,
    /// The model that reads; none: the watch cannot be on.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default = "to_session")]
    pub deliver: Vec<Deliver>,
    #[serde(default = "twenty_thousand")]
    pub max_bytes: u32,
    #[serde(default)]
    pub policy: WatchPolicy,
    /// The signature of all the other fields, made when the owner saves it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mac: String,
    /// The signature does not hold: the watch is off until the owner saves it again.
    #[serde(skip)]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Account {
    pub host: String,
    #[serde(default = "imaps")]
    pub port: u16,
    pub user: String,
    #[serde(default = "inbox")]
    pub mailbox: String,
    #[serde(default = "five_minutes")]
    pub poll_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sender {
    /// One whole address, kept in lower case.
    pub address: String,
    #[serde(default)]
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Auth {
    /// The name the owner's mail server gives itself in its `Authentication-Results` header.
    pub server: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Deliver {
    Desktop,
    Session,
    Telegram,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct WatchPolicy {
    pub cooldown_sec: u32,
    pub max_per_day: u32,
}

impl Default for WatchPolicy {
    fn default() -> Self {
        Self { cooldown_sec: 0, max_per_day: 20 }
    }
}

impl Account {
    /// Where the password goes and for whom (mail-watch.md section 2 rule 10): the server, its port and the user. The stored password is
    /// used only for the login it was saved for. The `://` tells the redactor that this line of the secret is no secret.
    pub fn login(&self) -> String {
        format!("imaps://{}:{} {}", self.host.to_ascii_lowercase(), self.port, self.user)
    }
}

fn imaps() -> u16 {
    993
}

fn inbox() -> String {
    "INBOX".into()
}

fn five_minutes() -> u32 {
    300
}

fn twenty_thousand() -> u32 {
    20_000
}

fn to_session() -> Vec<Deliver> {
    vec![Deliver::Session]
}

/// A DNS name: labels of letters, digits and `-`, at least two, no address literal.
pub fn dns_name(name: &str) -> bool {
    let label = |l: &str| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let labels: Vec<&str> = name.split('.').collect();
    name.len() <= 253 && labels.len() >= 2 && labels.iter().all(|l| label(l)) && !labels.last().is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit()))
}

/// One whole address in the plain form this feature accepts: `local@domain`, the local part of atom characters and dots.
pub fn plain_address(address: &str) -> bool {
    let Some((local, domain)) = address.rsplit_once('@') else { return false };
    let atom = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~".contains(&b);
    let dotted = !local.is_empty() && local.len() <= 64 && local.split('.').all(|part| !part.is_empty() && part.bytes().all(atom));
    address.len() <= MAX_ADDRESS && dotted && dns_name(domain)
}

/// Printable ASCII without the characters a command line of IMAP gives a meaning.
fn plain_text(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && text.bytes().all(|b| (0x20..0x7f).contains(&b))
}

impl Watch {
    /// The rules of mail-watch.md section 2; the first that fails, in words for the owner.
    pub fn check(&self) -> Result<(), String> {
        if !valid_name(&self.name) {
            return Err("the name has 1 to 64 lower-case letters, digits and hyphens".into());
        }
        let a = &self.account;
        if !dns_name(&a.host) {
            return Err("the server is a DNS name such as imap.example.com, not an address".into());
        }
        if a.port != 993 {
            return Err("the port is 993: the connection is encrypted from the first byte, and nothing else is spoken".into());
        }
        if !plain_text(&a.user, 200) {
            return Err("the user name has 1 to 200 plain characters".into());
        }
        if !plain_text(&a.mailbox, 200) {
            return Err("the mailbox has 1 to 200 plain characters (a name with other letters is not supported yet)".into());
        }
        if !(60..=3600).contains(&a.poll_seconds) {
            return Err("the mailbox is looked at every 60 to 3600 seconds".into());
        }
        if self.senders.is_empty() || self.senders.len() > MAX_SENDERS {
            return Err(format!("a watch has 1 to {MAX_SENDERS} senders"));
        }
        for (i, s) in self.senders.iter().enumerate() {
            if !plain_address(&s.address) || s.address != s.address.to_ascii_lowercase() {
                return Err("a sender is one whole address such as name@example.org, in lower case".into());
            }
            if self.senders[..i].iter().any(|o| o.address == s.address) {
                return Err("a sender is listed once".into());
            }
            if let Some(unknown) = s.tools.iter().find(|t| !TOOLS.contains(&t.as_str())) {
                return Err(format!("'{unknown}' is not a tool a reader can have"));
            }
            if s.tools.iter().enumerate().any(|(i, t)| s.tools[..i].contains(t)) {
                return Err("a tool is listed once".into());
            }
        }
        if !dns_name(&self.auth.server) {
            return Err("the mail server's own name is a DNS name such as mx.example.com".into());
        }
        if self.what.trim().is_empty() || self.what.chars().count() > MAX_WHAT {
            return Err(format!("the instruction to the reader has 1 to {MAX_WHAT} characters"));
        }
        if self.model.as_deref().is_some_and(|m| !valid_model_ref(m)) {
            return Err("the model is not a model of a provider".into());
        }
        if self.deliver.iter().enumerate().any(|(i, d)| self.deliver[..i].contains(d)) {
            return Err("a way of delivery is listed once".into());
        }
        if !(2000..=100_000).contains(&self.max_bytes) {
            return Err("a message is read up to 2000 to 100000 bytes".into());
        }
        if self.policy.cooldown_sec > 604_800 || !(1..=200).contains(&self.policy.max_per_day) {
            return Err("the pause is at most 7 days and a day has 1 to 200 messages".into());
        }
        Ok(())
    }

    /// The sender with this address, compared without case.
    pub fn sender(&self, address: &str) -> Option<&Sender> {
        let address = address.to_ascii_lowercase();
        self.senders.iter().find(|s| s.address == address)
    }
}
