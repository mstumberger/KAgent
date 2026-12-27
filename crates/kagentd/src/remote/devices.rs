//! The Paired devices, `<config>/remote-devices.json` (remote.md section 7.5, config.md section 35). The door reads them here; `update`
//! is what pairing and revoke write through.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::RwLock;

use chrono::{DateTime, Utc};
use kagent_core::remote::wire::{is_device_id, DeviceKey, DeviceList};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SCHEMA: u32 = 1;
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
}

impl Default for DeviceFile {
    fn default() -> Self {
        Self { schema_version: SCHEMA, machine: String::new(), devices: Vec::new(), revoked: Vec::new() }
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
    #[cfg(test)]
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
        Self {
            #[cfg(test)]
            path,
            file: RwLock::new(file),
        }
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

    /// Change the list and write it (0600, whole); nothing changes when it cannot be written. Built for the tests only
    /// until pairing, its first caller, exists.
    #[cfg(test)]
    pub fn update(&self, change: impl FnOnce(&mut DeviceFile)) -> Result<(), String> {
        let mut file = self.file.write().unwrap();
        let mut next = file.clone();
        change(&mut next);
        next.check()?;
        let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        kagent_core::atomic::write_with(&self.path, &bytes, kagent_core::atomic::Options::PRIVATE_SYNCED).map_err(|e| e.to_string())?;
        *file = next;
        Ok(())
    }
}
