//! What a watch has seen of its mailbox (mail-watch.md section 4): `<data>/mail-watch/state/<watch>.json`, written after a look was
//! handled. It is not signed: a crash or a change repeats a look at most, and the receipts stop a second reading.

use std::path::PathBuf;

use kagent_core::atomic::{write_with, Options};
use kagent_core::workflow::event::sha256_hex;
use serde::{Deserialize, Serialize};

use super::Account;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Seen {
    /// Of which account this is: another one starts from a new baseline, and so does an empty one (`start_anew`).
    pub account: String,
    pub uidvalidity: u32,
    /// The lowest number that was not looked at yet.
    pub next: u32,
    /// The server refused the password this many times in a row. At three the watch stops until the owner saves the password again.
    #[serde(default)]
    pub refused: u32,
}

/// The mark of an account in `Seen`.
pub fn mark(account: &Account) -> String {
    sha256_hex(serde_json::to_vec(account).unwrap_or_default().as_slice())
}

pub struct States {
    dir: PathBuf,
}

impl States {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, watch: &str) -> PathBuf {
        self.dir.join(format!("{watch}.json"))
    }

    /// What was seen; a file that is missing or cannot be read is nothing seen, which is a new baseline.
    pub fn get(&self, watch: &str) -> Option<Seen> {
        serde_json::from_slice(&std::fs::read(self.path(watch)).ok()?).ok()
    }

    /// The next look starts from a new baseline: the place is of no account any more. The count of refused logins stays. Nothing seen yet, or a
    /// file that cannot be read, is a new baseline already.
    pub fn start_anew(&self, watch: &str) -> std::io::Result<()> {
        match self.get(watch) {
            Some(seen) => self.save(watch, &Seen { account: String::new(), ..seen }),
            None => Ok(()),
        }
    }

    pub fn save(&self, watch: &str, seen: &Seen) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        write_with(&self.path(watch), &serde_json::to_vec_pretty(seen)?, Options::PRIVATE_SYNCED)
    }
}
