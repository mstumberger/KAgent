//! `<data>/desk/queue.json` (factory.md section 12.4, security work): the tickets the owner moved to `todo` that wait for their plan, and
//! his Gos that wait for a free run. The file is sealed with a key no tool can read (`<config>/runs.secret`), so a record that somebody else
//! wrote or changed starts nothing: such a file is set aside and the queue is empty and paused. `queue.seen` beside it holds the number of the last
//! write, so an older copy put back, or a file taken away, is refused the same way.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use kagent_core::audit::remote::{self, RemoteOrigin};
use kagent_core::workflow::pins::hmac_hex;
use serde::{Deserialize, Serialize};

use super::go::Caller;
use super::settings::Build;
use crate::tickets::Mover;

/// A start is tried at most this often: once, and once more after a restart or a start that failed.
pub const MAX_TRIES: u32 = 2;
pub const REFUSED: &str = "the queue's file is gone, is an older copy, was not written by KAgent or cannot be read: nothing of it starts";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    Queued,
    /// Written before the run starts, so that a restart knows that it was begun.
    Started,
    /// The ticket changed after the move: only the owner's Start or Plan goes on.
    Held,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Item {
    pub key: String,
    pub mover: Mover,
    pub at: DateTime<Utc>,
    /// The ticket's brief as the move left it.
    pub brief_hash: String,
    /// The desk's plan round at the move: another plan made since makes the record void.
    pub round: u32,
    pub state: ItemState,
    #[serde(default)]
    pub reason: String,
    /// Not before this time (the second try of a start that failed).
    #[serde(default)]
    pub not_before: Option<DateTime<Utc>>,
    #[serde(default)]
    pub tries: u32,
    /// The Paired device whose signed Start left this record: its plan is the device's, and the record goes when the device is out
    /// (remote.md section 10.2). Not written for the window's, so the seal of an older file holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by: Option<RemoteOrigin>,
}

impl Item {
    pub fn new(key: &str, mover: Mover, brief_hash: String, round: u32) -> Self {
        Self { key: key.into(), mover, at: Utc::now(), brief_hash, round, state: ItemState::Queued, reason: String::new(), not_before: None, tries: 0, started_by: remote::current() }
    }
}

/// A Go the owner said while `workflows.maxRuns` runs were active (factory.md section 12.7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaitingGo {
    pub key: String,
    pub plan_hash: String,
    pub caller: Caller,
    #[serde(default)]
    pub build: Option<Build>,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Data {
    pub paused: bool,
    /// Why it is paused, for the owner.
    pub why: String,
    pub items: Vec<Item>,
    pub goes: Vec<WaitingGo>,
    /// Grows with every write.
    seq: u64,
    /// HMAC-SHA256 (hex) of everything above.
    seal: String,
}

impl Data {
    fn seal_of(&self, key: &[u8]) -> String {
        let bare = Data { seal: String::new(), ..self.clone() };
        let mut msg = b"kagent desk queue 1\n".to_vec();
        msg.extend(serde_json::to_vec(&bare).unwrap_or_default());
        hmac_hex(key, &msg)
    }
}

/// `queue.seen`: the number of the last write.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    seq: u64,
    seal: String,
}

impl Seen {
    fn new(seq: u64, key: &[u8]) -> Self {
        Self { seq, seal: hmac_hex(key, format!("kagent desk queue seen 1\n{seq}").as_bytes()) }
    }

    fn read(path: &Path, key: &[u8]) -> Result<Option<u64>, String> {
        let Some(bytes) = bytes_of(path)? else { return Ok(None) };
        let seen: Seen = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if seen.seal != Self::new(seen.seq, key).seal {
            return Err("the seal of queue.seen does not match".into());
        }
        Ok(Some(seen.seq))
    }
}

/// `None`: no such file.
fn bytes_of(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub struct Queue {
    path: PathBuf,
    key: Vec<u8>,
    data: Mutex<Data>,
    /// Why the last write failed; the file is behind the memory until one goes through.
    unsaved: Mutex<Option<String>>,
    /// The devices of the records read from the disk are known (`Desk::adopt`): before that none of a device starts.
    adopted: AtomicBool,
}

fn read(path: &Path, key: &[u8]) -> Result<Data, String> {
    let seen = Seen::read(&path.with_extension("seen"), key)?;
    let Some(bytes) = bytes_of(path)? else {
        return if seen.is_none() { Ok(Data::default()) } else { Err("the file is gone".into()) };
    };
    let data: Data = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if data.seal != data.seal_of(key) {
        return Err("the seal does not match".into());
    }
    // The queue is written first: after a crash between the two it is ahead of what was seen, never behind.
    match seen {
        Some(seen) if data.seq >= seen => Ok(data),
        Some(_) => Err("it is an older copy".into()),
        None => Err("queue.seen is gone".into()),
    }
}

impl Queue {
    pub fn open(path: PathBuf, key: Vec<u8>) -> Self {
        let (data, refused) = match read(&path, &key) {
            Ok(d) => (d, false),
            Err(e) => {
                tracing::warn!("{}: {e}; {REFUSED}", path.display());
                if let Err(e) = std::fs::rename(&path, path.with_extension("json.refused")) {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        tracing::warn!("{}: cannot be set aside: {e}", path.display());
                    }
                }
                (Data { paused: true, why: REFUSED.into(), ..Default::default() }, true)
            }
        };
        let q = Self { path, key, data: Mutex::new(data), unsaved: Mutex::new(None), adopted: AtomicBool::new(false) };
        if refused {
            q.write(&mut q.data.lock().unwrap());
        }
        q
    }

    fn write(&self, data: &mut Data) {
        // At least the time, so a queue that starts again after a refusal is ahead of every copy made before.
        data.seq = (data.seq + 1).max(Utc::now().timestamp_millis().unsigned_abs());
        data.seal = data.seal_of(&self.key);
        let put = |path: &Path, bytes: serde_json::Result<Vec<u8>>| {
            let bytes = bytes.map_err(|e| e.to_string())?;
            kagent_core::atomic::write_with(path, &bytes, kagent_core::atomic::Options::PRIVATE_SYNCED).map_err(|e| e.to_string())
        };
        let saved = self
            .path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .map_err(|e| e.to_string())
            .and_then(|()| put(&self.path, serde_json::to_vec_pretty(data)))
            .and_then(|()| put(&self.path.with_extension("seen"), serde_json::to_vec(&Seen::new(data.seq, &self.key))));
        if let Err(e) = &saved {
            tracing::warn!("the desk's queue was not written ({}): {e}", self.path.display());
        }
        *self.unsaved.lock().unwrap() = saved.err();
    }

    pub(super) fn adopt(&self) {
        self.adopted.store(true, Ordering::SeqCst);
    }

    /// May this record start, as far as the device behind it goes?
    pub(super) fn may_start(&self, item: &Item) -> bool {
        item.started_by.is_none() || (self.adopted.load(Ordering::SeqCst) && !remote::is_out(&item.started_by))
    }

    /// Why the file is behind the queue in memory, when it is.
    pub fn unsaved(&self) -> Option<String> {
        self.unsaved.lock().unwrap().clone()
    }

    /// Change the queue; the file is written when something changed, or when the last write failed.
    pub fn change<R>(&self, f: impl FnOnce(&mut Data) -> R) -> R {
        let mut data = self.data.lock().unwrap();
        let before = data.clone();
        let out = f(&mut data);
        if *data != before || self.unsaved().is_some() {
            self.write(&mut data);
        }
        out
    }

    pub fn get(&self) -> Data {
        self.data.lock().unwrap().clone()
    }

    pub fn is_empty(&self) -> bool {
        let d = self.data.lock().unwrap();
        d.items.is_empty() && d.goes.is_empty()
    }

    pub fn paused(&self) -> bool {
        self.data.lock().unwrap().paused
    }

    /// A new record in place of an older one of the same ticket.
    pub fn put(&self, item: Item) {
        self.change(|d| {
            d.items.retain(|i| i.key != item.key);
            d.items.push(item);
        });
    }

    /// The ticket left `todo`: a record that did not start yet goes.
    pub fn leave(&self, key: &str) {
        self.change(|d| d.items.retain(|i| i.key != key || i.state == ItemState::Started));
    }

    pub fn remove(&self, key: &str) {
        self.change(|d| d.items.retain(|i| i.key != key));
    }

    pub fn edit(&self, key: &str, f: impl FnOnce(&mut Item)) {
        self.change(|d| {
            if let Some(i) = d.items.iter_mut().find(|i| i.key == key) {
                f(i);
            }
        });
    }

    /// Keep a Go that waits; false when one of this ticket waited already (it is replaced, its time kept when the plan is the same).
    pub fn put_go(&self, mut go: WaitingGo) -> bool {
        self.change(|d| {
            let old = d.goes.iter().position(|g| g.key == go.key).map(|i| d.goes.remove(i));
            let same = old.as_ref().is_some_and(|o| o.plan_hash == go.plan_hash);
            if let (Some(o), true) = (&old, same) {
                go.at = o.at;
            }
            d.goes.push(go);
            d.goes.sort_by_key(|g| g.at);
            !same
        })
    }

    pub fn go_waits(&self, key: &str) -> bool {
        self.data.lock().unwrap().goes.iter().any(|g| g.key == key)
    }

    pub fn forget_go(&self, key: &str) {
        self.change(|d| d.goes.retain(|g| g.key != key));
    }
}
