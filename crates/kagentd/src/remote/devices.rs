//! The Paired devices, `<config>/remote-devices.json` (remote.md section 7.5, config.md section 35). The door reads them here; `update`
//! is what pairing and revoke write through.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::RwLock;

use chrono::{DateTime, TimeDelta, Utc};
use kagent_core::remote::pair::PairRequest;
use kagent_core::remote::wire::{is_device_id, DeviceKey, DeviceList};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SCHEMA: u32 = 1;
/// A phone that was paired and not seen for this long is forgotten.
const UNSEEN: TimeDelta = TimeDelta::minutes(10);
const SEEN_EVERY: TimeDelta = TimeDelta::minutes(1);
pub const MAX_DEVICES: usize = 10;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub tls_key: String,
    pub step_up_key: String,
    pub paired_at: DateTime<Utc>,
    #[serde(default)]
    pub last_seen: Option<DateTime<Utc>>,
    #[serde(default)]
    pub failures: u32,
    /// When the last of them was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokedDevice {
    pub id: String,
    pub name: String,
    pub at: DateTime<Utc>,
    pub cause: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceFile {
    pub schema_version: u32,
    #[serde(default)]
    pub machine: String,
    pub devices: Vec<Device>,
    #[serde(default)]
    pub revoked: Vec<RevokedDevice>,
    /// Every key of a device that was revoked: none of them is paired again (section 7.5). Never shortened, unlike `revoked`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked_keys: Vec<String>,
}

impl Default for DeviceFile {
    fn default() -> Self {
        Self { schema_version: SCHEMA, machine: String::new(), devices: Vec::new(), revoked: Vec::new(), revoked_keys: Vec::new() }
    }
}

impl DeviceFile {
    fn check(&self) -> Result<(), &'static str> {
        let mut seen = HashSet::new();
        if self.schema_version != SCHEMA {
            Err("another schema version")
        } else if self.devices.len() > MAX_DEVICES {
            Err("too many devices")
        } else if !self.devices.iter().all(|d| is_device_id(&d.id) && seen.insert(&d.id)) {
            Err("a device id is malformed or there twice")
        } else {
            Ok(())
        }
    }
}

/// What the list says about an id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    Paired { name: String },
    Revoked { name: String },
    Unknown,
}

pub struct Devices {
    /// Where `update` writes.
    path: PathBuf,
    file: RwLock<DeviceFile>,
}


impl Devices {
    /// A file that cannot be read is moved to `.damaged` and nobody is paired.
    pub fn load(path: PathBuf) -> Self {
        let file = match std::fs::read(&path) {
            Ok(bytes) => {
                let read = serde_json::from_slice::<DeviceFile>(&bytes).map_err(|e| e.to_string()).and_then(|f| f.check().map(|()| f).map_err(str::to_string));
                read.unwrap_or_else(|why| {
                    tracing::warn!("{} is damaged ({why}); moved to .damaged, no device is paired", path.display());
                    let _ = std::fs::rename(&path, path.with_extension("damaged"));
                    DeviceFile::default()
                })
            }
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!("{} cannot be read ({e}); no device is paired", path.display());
                }
                DeviceFile::default()
            }
        };
        Self { path, file: RwLock::new(file) }
    }

    /// A revoked id stays revoked, also when it is in both lists.
    pub fn standing(&self, id: &str) -> Standing {
        let file = self.file.read().unwrap();
        if let Some(r) = file.revoked.iter().find(|r| r.id == id) {
            return Standing::Revoked { name: r.name.clone() };
        }
        file.devices.iter().find(|d| d.id == id).map_or(Standing::Unknown, |d| Standing::Paired { name: d.name.clone() })
    }

    /// What the Gateway's door is told: every Paired device with its TLS key, and the revoked ids.
    pub fn for_the_gateway(&self) -> DeviceList {
        let file = self.file.read().unwrap();
        DeviceList {
            devices: file.devices.iter().filter(|d| !file.revoked.iter().any(|r| r.id == d.id)).map(|d| DeviceKey { id: d.id.clone(), tls_key: d.tls_key.clone() }).collect(),
            revoked: file.revoked.iter().map(|r| r.id.clone()).collect(),
        }
    }

    pub fn all(&self) -> Vec<Device> {
        self.file.read().unwrap().devices.clone()
    }

    /// A device was here; written at most once a minute.
    pub fn seen(&self, id: &str, now: DateTime<Utc>) -> Result<(), String> {
        let fresh = |d: &Device| d.last_seen.is_some_and(|at| (now - at).abs() < SEEN_EVERY);
        if self.file.read().unwrap().devices.iter().find(|d| d.id == id).is_none_or(fresh) {
            return Ok(());
        }
        self.update(|f| {
            if let Some(d) = f.devices.iter_mut().find(|d| d.id == id) {
                d.last_seen = Some(now);
            }
            Ok(())
        })
    }

    pub fn count(&self) -> usize {
        self.file.read().unwrap().devices.len()
    }

    fn write(&self, file: &DeviceFile) -> Result<(), String> {
        file.check()?;
        let bytes = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
        kagent_core::atomic::write_with(&self.path, &bytes, kagent_core::atomic::Options::PRIVATE_SYNCED).map_err(|e| format!("{}: {e}", self.path.display()))
    }

    /// Change the list and write it (0600, whole); nothing changes when `change` refuses or it cannot be written.
    pub fn update<T, E: From<String>>(&self, change: impl FnOnce(&mut DeviceFile) -> Result<T, E>) -> Result<T, E> {
        let mut file = self.file.write().unwrap();
        let mut next = file.clone();
        let done = change(&mut next)?;
        self.write(&next)?;
        *file = next;
        Ok(done)
    }

    /// `update` for a change that takes something away from a device: it is in force also when it cannot be written, and the reason comes
    /// back beside it. The next change that is written writes it too.
    pub fn update_anyway<T, E>(&self, change: impl FnOnce(&mut DeviceFile) -> Result<T, E>) -> Result<(T, Option<String>), E> {
        let mut file = self.file.write().unwrap();
        let mut next = file.clone();
        let done = change(&mut next)?;
        let why = self.write(&next).err();
        *file = next;
        Ok((done, why))
    }

    /// The id of this machine, `m_` and 16 hex: made once, then kept.
    pub fn machine(&self) -> Result<String, String> {
        let is_one = |m: &str| m.strip_prefix("m_").is_some_and(|h| h.len() == 16 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        let held = self.file.read().unwrap().machine.clone();
        if is_one(&held) {
            return Ok(held);
        }
        self.update(|f| {
            if !is_one(&f.machine) {
                f.machine = format!("m_{}", hex(8));
            }
            Ok(f.machine.clone())
        })
    }

    /// Write down a phone whose request was proved: under the lock of the list, so two at once cannot pass the most.
    pub fn pair(&self, request: &PairRequest, now: DateTime<Utc>) -> Result<Device, NotPaired> {
        self.update(|f| {
            if f.devices.len() >= MAX_DEVICES {
                return Err(NotPaired::Conflict(format!("{MAX_DEVICES} phones are paired: revoke one first")));
            }
            let new = [&request.device_key, &request.step_up_key];
            if f.devices.iter().any(|d| new.contains(&&d.tls_key) || new.contains(&&d.step_up_key)) {
                return Err(NotPaired::Conflict("this phone's key is known already".into()));
            }
            if f.revoked_keys.iter().any(|k| new.contains(&k)) {
                return Err(NotPaired::Conflict("this phone's key was revoked: it needs a new one".into()));
            }
            let taken = |id: &String| f.devices.iter().any(|d| d.id == *id) || f.revoked.iter().any(|r| r.id == *id);
            let id = std::iter::repeat_with(|| format!("d_{}", hex(4))).find(|id| !taken(id)).unwrap_or_default();
            let device = Device { id, name: request.name.clone(), tls_key: request.device_key.clone(), step_up_key: request.step_up_key.clone(), paired_at: now, last_seen: None, failures: 0, failed_at: None, push: None };
            f.devices.push(device.clone());
            Ok(device)
        })
    }

    /// When the next phone that was never seen is forgotten.
    pub fn next_unseen(&self) -> Option<DateTime<Utc>> {
        self.file.read().unwrap().devices.iter().filter(|d| d.last_seen.is_none()).map(|d| d.paired_at + UNSEEN).min()
    }

    /// Forget the phones that were paired 10 minutes ago and never came: their answer was lost (section 7.3).
    pub fn forget_unseen(&self, now: DateTime<Utc>) -> Result<Vec<Device>, String> {
        if self.next_unseen().is_none_or(|at| at > now) {
            return Ok(Vec::new());
        }
        self.update(|f| {
            let (gone, stay) = std::mem::take(&mut f.devices).into_iter().partition(|d| d.last_seen.is_none() && d.paired_at + UNSEEN <= now);
            f.devices = stay;
            Ok(gone)
        })
    }
}

/// Why a phone was not written down.
#[derive(Debug, PartialEq, Eq)]
pub enum NotPaired {
    Conflict(String),
    NotWritten(String),
}

impl From<String> for NotPaired {
    fn from(why: String) -> Self {
        Self::NotWritten(why)
    }
}

/// `n` random bytes in hex.
fn hex(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
