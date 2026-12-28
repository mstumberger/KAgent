//! The Gateway key (remote.md section 6.1): `gk_` and 32 random bytes in hex, one at a time. The key itself is in one place, the Gateway's
//! file `<config>/gateway/gateway-key.secret`; the daemon keeps its SHA-256.

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use chrono::{DateTime, Utc};
use kagent_core::atomic::{write_with, Options};
use kagent_core::remote::{FOLDER, KEY_FILE};
use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::capture::keys::hash_of;
use crate::server::token_eq;

pub const PREFIX: &str = "gk_";
/// Hex characters after the prefix.
const HEX: usize = 64;
const REDACTED: &str = "<redacted: KAgent Gateway key>";

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Record {
    /// SHA-256 of the key, hex.
    hash: String,
    issued_at: DateTime<Utc>,
}

pub struct GatewayKey {
    /// `<config>/gateway-key.json`.
    record_path: PathBuf,
    /// `<config>/gateway`, the Gateway's own folder.
    folder: PathBuf,
    record: RwLock<Option<Record>>,
}

fn is_hex(s: &str) -> bool {
    s.len() == HEX && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{} could not be deleted: {e}", path.display())),
        _ => Ok(()),
    }
}

impl GatewayKey {
    /// A damaged record is moved to `.damaged` and there is no key.
    pub fn load(config: &Path) -> Self {
        let record_path = config.join("gateway-key.json");
        let record = std::fs::read(&record_path).ok().and_then(|bytes| {
            let found = serde_json::from_slice::<Record>(&bytes).ok().filter(|r| is_hex(&r.hash));
            if found.is_none() {
                tracing::warn!("{} is damaged; moved to .damaged, there is no Gateway key", record_path.display());
                let _ = std::fs::rename(&record_path, record_path.with_extension("damaged"));
            }
            found
        });
        Self { record_path, folder: config.join(FOLDER), record: RwLock::new(record) }
    }

    fn secret_path(&self) -> PathBuf {
        self.folder.join(KEY_FILE)
    }

    pub fn exists(&self) -> bool {
        self.record.read().unwrap().is_some()
    }

    pub fn issued_at(&self) -> Option<DateTime<Utc>> {
        self.record.read().unwrap().as_ref().map(|r| r.issued_at)
    }

    /// Whether `presented` is the key in force.
    pub fn matches(&self, presented: &str) -> bool {
        let record = self.record.read().unwrap();
        presented.strip_prefix(PREFIX).is_some_and(is_hex) && record.as_ref().is_some_and(|r| token_eq(&hash_of(presented), &r.hash))
    }

    /// Make a key and write both files; the one before stops at once. After a failure there is no key.
    pub fn issue(&self, now: DateTime<Utc>) -> Result<(), String> {
        let mut record = self.record.write().unwrap();
        *record = None;
        match self.write_new(now) {
            Ok(new) => {
                *record = Some(new);
                Ok(())
            }
            Err(e) => {
                let left: Vec<String> = [remove(&self.record_path), remove(&self.secret_path())].into_iter().filter_map(Result::err).collect();
                Err([vec![format!("no Gateway key was made: {e}")], left].concat().join("; "))
            }
        }
    }

    fn write_new(&self, now: DateTime<Utc>) -> Result<Record, String> {
        self.own_folder()?;
        let mut bytes = [0u8; HEX / 2];
        rand::rng().fill_bytes(&mut bytes);
        let key = format!("{PREFIX}{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
        let record = Record { hash: hash_of(&key), issued_at: now };
        let text = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
        // The record first: a crash between the two leaves a hash that no file's key has.
        write_with(&self.record_path, &text, Options::PRIVATE_SYNCED).map_err(|e| format!("{}: {e}", self.record_path.display()))?;
        write_with(&self.secret_path(), key.as_bytes(), Options::PRIVATE_SYNCED).map_err(|e| format!("{}: {e}", self.secret_path().display()))?;
        Ok(record)
    }

    /// The Gateway's folder, 0700 and a folder of its own: never a link that leads elsewhere.
    fn own_folder(&self) -> Result<(), String> {
        let at = |e: std::io::Error| format!("{}: {e}", self.folder.display());
        if std::fs::symlink_metadata(&self.folder).is_err() {
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.folder).map_err(at)?;
        }
        if !std::fs::symlink_metadata(&self.folder).map_err(at)?.is_dir() {
            return Err(format!("{} is not a folder", self.folder.display()));
        }
        std::fs::set_permissions(&self.folder, std::fs::Permissions::from_mode(0o700)).map_err(at)
    }

    /// The key ends now, whatever happens to its files; an error says which file is still there.
    pub fn revoke(&self) -> Result<(), String> {
        let mut record = self.record.write().unwrap();
        *record = None;
        let record_gone = remove(&self.record_path).map_err(|e| format!("the Gateway key is refused now, but it would count again after a restart of KAgent: {e}"));
        let secret_gone = remove(&self.secret_path());
        record_gone.and(secret_gone)
    }
}

/// `text` with every Gateway key taken out: the daemon keeps no key to compare with, so by its shape (token-guard.md section 3).
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(PREFIX) {
        let after = &rest[i + PREFIX.len()..];
        if after.get(..HEX).is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit())) {
            out.push_str(&rest[..i]);
            out.push_str(REDACTED);
            rest = &after[HEX..];
        } else {
            out.push_str(&rest[..i + PREFIX.len()]);
            rest = after;
        }
    }
    out + rest
}
