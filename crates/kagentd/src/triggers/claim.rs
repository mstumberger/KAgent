//! The receipts (triggers.md section 4): what is written before a run starts, so one event never starts two runs. The exclusive create in
//! `claim` is the only way to a start. A file that exists and cannot be read, or whose signature does not hold, counts as a claim: nothing
//! starts.

use std::fs::File;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Local};
use kagent_core::atomic::{write_with, Options};
use kagent_core::workflow::event::{sha256_hex, Event};
use serde::{Deserialize, Serialize};

use super::seal::{Seal, NO_KEY};

/// The owner's decision D7. A poll looks back at most 7 days, so an older key cannot come again.
pub const KEEP_DAYS: i64 = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReceiptState {
    /// Written before the start. With no run after a restart: claimed, never started.
    Claimed,
    Started,
    /// The engine refused the start: no run was made.
    Refused,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Receipt {
    pub key: String,
    pub payload_hash: String,
    pub at: DateTime<Local>,
    pub state: ReceiptState,
    pub event: Event,
    pub depth: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The signature of the trigger's id and all the other fields.
    #[serde(default)]
    pub mac: String,
}

impl Receipt {
    /// The name of its file, from its key.
    pub fn hash(&self) -> String {
        sha256_hex(self.key.as_bytes())
    }

    /// What is signed. The time in UTC: another time zone of the machine writes it another way.
    fn bare(&self) -> serde_json::Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        (v["mac"], v["at"]) = ("".into(), self.at.to_utc().to_rfc3339().into());
        v
    }

    /// The record is the one the receipt was written for.
    pub fn intact(&self) -> bool {
        self.event.check().is_ok() && self.event.key() == self.key && self.event.payload_hash() == self.payload_hash
    }
}

/// What a claim found.
#[derive(Debug, Clone, PartialEq)]
pub enum Claim {
    /// This call wrote the receipt: it, and only it, may start the run.
    Mine(Box<Receipt>),
    /// The same event was claimed before; the run it started, if one did.
    Duplicate(Option<String>),
    /// The same key with another record.
    Mismatch,
}

pub struct Receipts {
    dir: PathBuf,
    seal: Seal,
}

pub(crate) fn make_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

/// The entries of a folder are on the disk.
pub(crate) fn sync_dir(dir: &Path) -> std::io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Make the file, exclusively, and fill it. One that could not be filled is taken away again: else its event was used up and started nothing.
pub(crate) fn create(path: &Path, fill: impl FnOnce(&mut File) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    fill(&mut file).inspect_err(|_| {
        let _ = std::fs::remove_file(path);
    })
}

impl Receipts {
    /// `<data>/triggers/receipts`.
    pub fn new(dir: PathBuf, seal: Seal) -> Self {
        Self { dir, seal }
    }

    /// The bytes of a receipt with its signature.
    fn text(&self, trigger: &str, receipt: &Receipt) -> std::io::Result<Vec<u8>> {
        let mac = self.seal.of("trigger receipt", trigger, &receipt.bare()).ok_or_else(|| std::io::Error::other(NO_KEY))?;
        Ok(serde_json::to_vec_pretty(&Receipt { mac, ..receipt.clone() })?)
    }

    /// A receipt whose signature holds.
    fn read(&self, trigger: &str, path: &Path) -> Option<Receipt> {
        let receipt: Receipt = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        self.seal.holds("trigger receipt", trigger, &receipt.bare(), &receipt.mac).then_some(receipt)
    }

    fn path(&self, trigger: &str, hash: &str) -> PathBuf {
        self.dir.join(trigger).join(format!("{hash}.json"))
    }

    /// What is there for this event already; `None`: nothing.
    pub fn found(&self, trigger: &str, event: &Event) -> Option<Claim> {
        let path = self.path(trigger, &sha256_hex(event.key().as_bytes()));
        // A link or an unreadable file is there too.
        std::fs::symlink_metadata(&path).ok()?;
        Some(match self.read(trigger, &path) {
            Some(r) if r.payload_hash != event.payload_hash() => Claim::Mismatch,
            Some(r) => Claim::Duplicate(r.run),
            None => Claim::Duplicate(None),
        })
    }

    /// Claim the event. The file is made with exclusive create and is on the disk before this returns; an error means nothing may start.
    pub fn claim(&self, trigger: &str, event: &Event, depth: u32, now: DateTime<Local>) -> std::io::Result<Claim> {
        let receipt = Receipt { key: event.key(), payload_hash: event.payload_hash(), at: now, state: ReceiptState::Claimed, event: event.clone(), depth, run: None, reason: None, mac: String::new() };
        let text = self.text(trigger, &receipt)?;
        let path = self.path(trigger, &receipt.hash());
        let folder = self.dir.join(trigger);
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
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(self.found(trigger, event).unwrap_or(Claim::Duplicate(None))),
            Err(e) => Err(e),
        }
    }

    /// Write what became of a claimed receipt.
    pub fn save(&self, trigger: &str, receipt: &Receipt) -> std::io::Result<()> {
        write_with(&self.path(trigger, &receipt.hash()), &self.text(trigger, receipt)?, Options::PRIVATE_SYNCED)
    }

    /// The receipt a route names; anything but 64 hex names none.
    pub fn get(&self, trigger: &str, hash: &str) -> Option<Receipt> {
        let ok = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        ok.then(|| self.read(trigger, &self.path(trigger, hash))).flatten()
    }

    fn files(&self, trigger: &str) -> Vec<(PathBuf, DateTime<Local>)> {
        let entries = std::fs::read_dir(self.dir.join(trigger)).into_iter().flatten().flatten();
        entries.filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?.into()))).collect()
    }

    /// The receipts whose signature holds, newest first.
    pub fn list(&self, trigger: &str) -> Vec<Receipt> {
        let mut all: Vec<Receipt> = self.files(trigger).iter().filter_map(|(p, _)| self.read(trigger, p)).collect();
        all.sort_by_key(|r| std::cmp::Reverse(r.at));
        all
    }

    /// The runs of this day (a refused start is none). A file not written since midnight is not of today and is not read; one that does not
    /// hold counts, so nobody makes room by changing it.
    pub fn today(&self, trigger: &str, now: DateTime<Local>) -> usize {
        let day = now.date_naive();
        self.files(trigger).iter().filter(|(_, written)| written.date_naive() >= day).filter(|(p, _)| self.read(trigger, p).is_none_or(|r| r.at.date_naive() == day && r.state != ReceiptState::Refused)).count()
    }

    /// Remove the receipts older than `KEEP_DAYS`; how many.
    pub fn trim(&self, now: DateTime<Local>) -> usize {
        let folders = std::fs::read_dir(&self.dir).into_iter().flatten().flatten();
        folders
            .map(|f| f.file_name().to_string_lossy().to_string())
            .map(|trigger| {
                let old = |(path, written): &(PathBuf, DateTime<Local>)| now - self.read(&trigger, path).map_or(*written, |r| r.at) > Duration::days(KEEP_DAYS);
                self.files(&trigger).into_iter().filter(old).filter(|(path, _)| std::fs::remove_file(path).is_ok()).count()
            })
            .sum()
    }

    /// The trigger is gone.
    pub fn remove(&self, trigger: &str) {
        let _ = std::fs::remove_dir_all(self.dir.join(trigger));
    }
}
