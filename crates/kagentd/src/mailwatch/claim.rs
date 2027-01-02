//! The receipts of a watch (mail-watch.md section 6): written before anything of a message's body is fetched, so no message is read
//! twice. The exclusive create is the only way to a reading. A file that exists and cannot be read, or whose signature does not hold,
//! counts as a claim: nothing is read.

use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Local};
use kagent_core::atomic::{write_with, Options};
use kagent_core::workflow::event::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::triggers::claim::{create, make_dir, sync_dir};
use crate::triggers::seal::{Seal, NO_KEY};

pub const KEEP_DAYS: i64 = 90;
const KIND: &str = "mail-watch receipt";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReceiptState {
    /// Written before the reading. With no answer after a restart: claimed, never read.
    Claimed,
    Read,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Receipt {
    /// `mail:<watch>:<uidvalidity>:<uid>`.
    pub key: String,
    /// The SHA-256 of the message's header block.
    pub payload_hash: String,
    pub at: DateTime<Local>,
    pub state: ReceiptState,
    pub uidvalidity: u32,
    pub uid: u32,
    /// The conversation the answer is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Why the reading failed: a fixed sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The signature of the watch's id and all the other fields.
    #[serde(default)]
    pub mac: String,
}

pub fn key(watch: &str, uidvalidity: u32, uid: u32) -> String {
    format!("mail:{watch}:{uidvalidity}:{uid}")
}

impl Receipt {
    /// What is signed. The time in UTC: another time zone of the machine writes it another way.
    fn bare(&self) -> serde_json::Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        (v["mac"], v["at"]) = ("".into(), self.at.to_utc().to_rfc3339().into());
        v
    }
}

/// What a claim found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    /// This call wrote the receipt: it, and only it, may read the message.
    Mine(Box<Receipt>),
    /// The same message was claimed before.
    Duplicate,
    /// The same number with other headers.
    Mismatch,
}

pub struct Receipts {
    dir: PathBuf,
    seal: Seal,
}

impl Receipts {
    /// `<data>/mail-watch/receipts`.
    pub fn new(dir: PathBuf, seal: Seal) -> Self {
        Self { dir, seal }
    }

    fn text(&self, watch: &str, receipt: &Receipt) -> std::io::Result<Vec<u8>> {
        let mac = self.seal.of(KIND, watch, &receipt.bare()).ok_or_else(|| std::io::Error::other(NO_KEY))?;
        Ok(serde_json::to_vec_pretty(&Receipt { mac, ..receipt.clone() })?)
    }

    /// A receipt whose signature holds.
    fn read(&self, watch: &str, path: &Path) -> Option<Receipt> {
        let receipt: Receipt = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        self.seal.holds(KIND, watch, &receipt.bare(), &receipt.mac).then_some(receipt)
    }

    fn path(&self, watch: &str, key: &str) -> PathBuf {
        self.dir.join(watch).join(format!("{}.json", sha256_hex(key.as_bytes())))
    }

    /// What is there for this message already; `None`: nothing. A link or an unreadable file is there too.
    pub fn found(&self, watch: &str, key: &str, payload_hash: &str) -> Option<Claim> {
        let path = self.path(watch, key);
        std::fs::symlink_metadata(&path).ok()?;
        Some(match self.read(watch, &path) {
            Some(r) if r.payload_hash != payload_hash => Claim::Mismatch,
            _ => Claim::Duplicate,
        })
    }

    /// Claim the message. The file is made with exclusive create and is on the disk before this returns; an error means nothing may be read.
    pub fn claim(&self, watch: &str, uidvalidity: u32, uid: u32, headers: &[u8], now: DateTime<Local>) -> std::io::Result<Claim> {
        let receipt = Receipt { key: key(watch, uidvalidity, uid), payload_hash: sha256_hex(headers), at: now, state: ReceiptState::Claimed, uidvalidity, uid, session: None, reason: None, mac: String::new() };
        let text = self.text(watch, &receipt)?;
        let path = self.path(watch, &receipt.key);
        let folder = self.dir.join(watch);
        if !folder.is_dir() {
            make_dir(&folder)?;
            // The new folder itself has to be there after a crash.
            [Some(self.dir.as_path()), self.dir.parent()].into_iter().flatten().try_for_each(sync_dir)?;
        }
        let made = create(&path, |file| {
            file.write_all(&text)?;
            file.sync_all()?;
            sync_dir(&folder)
        });
        match made {
            Ok(()) => Ok(Claim::Mine(Box::new(receipt))),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(self.found(watch, &receipt.key, &receipt.payload_hash).unwrap_or(Claim::Duplicate)),
            Err(e) => Err(e),
        }
    }

    /// The receipt of this message as it is on the disk now.
    pub fn get(&self, watch: &str, key: &str) -> Option<Receipt> {
        self.read(watch, &self.path(watch, key))
    }

    /// Write what became of a claimed receipt.
    pub fn save(&self, watch: &str, receipt: &Receipt) -> std::io::Result<()> {
        write_with(&self.path(watch, &receipt.key), &self.text(watch, receipt)?, Options::PRIVATE_SYNCED)
    }

    fn files(&self, watch: &str) -> Vec<(PathBuf, DateTime<Local>)> {
        let entries = std::fs::read_dir(self.dir.join(watch)).into_iter().flatten().flatten();
        entries.filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?.into()))).collect()
    }

    /// The receipts whose signature holds, newest first.
    pub fn list(&self, watch: &str) -> Vec<Receipt> {
        let mut all: Vec<Receipt> = self.files(watch).iter().filter_map(|(p, _)| self.read(watch, p)).collect();
        all.sort_by_key(|r| std::cmp::Reverse(r.at));
        all
    }

    /// The claims of this day. A file that does not hold counts, so nobody makes room by changing it.
    pub fn today(&self, watch: &str, now: DateTime<Local>) -> usize {
        let day = now.date_naive();
        self.files(watch).iter().filter(|(_, written)| written.date_naive() >= day).filter(|(p, _)| self.read(watch, p).is_none_or(|r| r.at.date_naive() == day)).count()
    }

    /// When the last message was claimed.
    pub fn last(&self, watch: &str) -> Option<DateTime<Local>> {
        self.list(watch).first().map(|r| r.at)
    }

    /// Remove the receipts older than `KEEP_DAYS`; how many.
    pub fn trim(&self, now: DateTime<Local>) -> usize {
        let folders = std::fs::read_dir(&self.dir).into_iter().flatten().flatten();
        folders
            .map(|f| f.file_name().to_string_lossy().to_string())
            .map(|watch| {
                let old = |(path, written): &(PathBuf, DateTime<Local>)| now - self.read(&watch, path).map_or(*written, |r| r.at) > Duration::days(KEEP_DAYS);
                self.files(&watch).into_iter().filter(old).filter(|(path, _)| std::fs::remove_file(path).is_ok()).count()
            })
            .sum()
    }
}
