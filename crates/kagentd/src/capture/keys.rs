//! The capture keys and the pairing code (extension.md section 3). A key is `kc_` and 32 random bytes in hex; the file keeps only its
//! SHA-256, so reading the file gives nothing to send. The code lives in memory: a restart forgets it.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Utc};
use rand::{Rng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::server::token_eq;

pub const CODE_TTL: Duration = Duration::from_secs(120);
pub const MAX_KEYS: usize = 10;
/// Wrong codes that lock pairing, and for how long.
pub const WRONG_LIMIT: u32 = 5;
pub const LOCK: Duration = Duration::from_secs(300);
/// `lastUsedAt` is written at most this often per key.
const USE_WRITE: Duration = Duration::from_secs(60);
pub const MAX_NAME: usize = 40;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: String,
    name: String,
    extension_id: String,
    /// SHA-256 of the key, hex.
    hash: String,
    created_at: DateTime<Utc>,
    #[serde(default)]
    last_used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    keys: Vec<Record>,
}

/// A key as the window lists it: never the hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyView {
    pub id: String,
    pub name: String,
    pub extension_id: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

impl From<&Record> for KeyView {
    fn from(r: &Record) -> Self {
        Self { id: r.id.clone(), name: r.name.clone(), extension_id: r.extension_id.clone(), created_at: r.created_at, last_used_at: r.last_used_at }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairError {
    /// Too many wrong codes: the seconds that are left of the lock.
    Locked(u64),
    /// A wrong code, no code in force, or an expired one: the same answer for all three.
    Wrong,
    /// `MAX_KEYS` keys exist.
    Full,
    Failed(String),
}

#[derive(Default)]
struct Inner {
    records: Vec<Record>,
    code: Option<(String, SystemTime)>,
    wrong: u32,
    locked_until: Option<SystemTime>,
    last_write: HashMap<String, SystemTime>,
}

pub struct Keys {
    path: PathBuf,
    inner: Mutex<Inner>,
}

pub fn hash_of(key: &str) -> String {
    Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn random_hex(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Keys {
    /// The keys of `path`. A file that cannot be read is moved aside (`.damaged`) and the list starts empty: a key that cannot be
    /// read cannot be used, and nothing is overwritten.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let records = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<File>(&text) {
                Ok(f) => f.keys,
                Err(e) => {
                    tracing::warn!("capture keys: {} is damaged ({e}); moved to .damaged", path.display());
                    let _ = std::fs::rename(&path, path.with_extension("damaged"));
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        Self { path, inner: Mutex::new(Inner { records, ..Default::default() }) }
    }

    fn save(&self, records: &[Record]) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&File { keys: records.to_vec() }).map_err(|e| e.to_string())?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = self.path.with_extension("tmp");
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
        f.write_all(&bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    pub fn list(&self) -> Vec<KeyView> {
        self.inner.lock().unwrap().records.iter().map(KeyView::from).collect()
    }

    /// A new code, good for `CODE_TTL`; a code in force is replaced. Refused while pairing is locked.
    pub fn new_code(&self, now: SystemTime) -> Result<(String, SystemTime), PairError> {
        let mut inner = self.inner.lock().unwrap();
        if let Some(left) = lock_left(&inner, now) {
            return Err(PairError::Locked(left));
        }
        let code = format!("{:06}", rand::rng().random_range(0..1_000_000u32));
        let expires = now + CODE_TTL;
        inner.code = Some((code.clone(), expires));
        Ok((code, expires))
    }

    /// When the code in force expires (never the code).
    pub fn pending(&self, now: SystemTime) -> Option<SystemTime> {
        self.inner.lock().unwrap().code.as_ref().filter(|(_, at)| *at > now).map(|(_, at)| *at)
    }

    /// Pair: a right code, in time, makes a key and is used up. Five wrong guesses lock pairing and discard the code.
    pub fn pair(&self, guess: &str, extension_id: &str, name: &str, now: SystemTime) -> Result<(String, KeyView), PairError> {
        let mut inner = self.inner.lock().unwrap();
        if let Some(left) = lock_left(&inner, now) {
            return Err(PairError::Locked(left));
        }
        // Always one comparison, against the code or a dummy of the same shape, so a missing code is not told by the time it takes.
        let live = inner.code.clone().filter(|(_, at)| *at > now);
        let right = live.as_ref().map_or("------", |(c, _)| c.as_str());
        let ok = token_eq(right, guess.trim()) && live.is_some();
        if !ok {
            inner.wrong += 1;
            if inner.wrong >= WRONG_LIMIT {
                inner.code = None;
                inner.wrong = 0;
                inner.locked_until = Some(now + LOCK);
            }
            return Err(PairError::Wrong);
        }
        if inner.records.len() >= MAX_KEYS {
            return Err(PairError::Full);
        }
        inner.code = None;
        inner.wrong = 0;
        let key = format!("kc_{}", random_hex(32));
        let name = name.trim();
        let record = Record {
            id: format!("k_{}", random_hex(4)),
            name: if name.is_empty() { "Browser extension".into() } else { name.chars().take(MAX_NAME).collect() },
            extension_id: extension_id.to_string(),
            hash: hash_of(&key),
            created_at: DateTime::<Utc>::from(now),
            last_used_at: None,
        };
        let view = KeyView::from(&record);
        let mut next = inner.records.clone();
        next.push(record);
        self.save(&next).map_err(PairError::Failed)?;
        inner.records = next;
        Ok((key, view))
    }

    /// The key a bearer value is, or `None`. Every hash is compared, in constant time each.
    pub fn authenticate(&self, presented: &str, now: SystemTime) -> Option<KeyView> {
        let hash = hash_of(presented);
        let mut inner = self.inner.lock().unwrap();
        let mut found = None;
        for (i, r) in inner.records.iter().enumerate() {
            if token_eq(&r.hash, &hash) {
                found = Some(i);
            }
        }
        let i = found?;
        let id = inner.records[i].id.clone();
        let due = inner.last_write.get(&id).is_none_or(|at| now.duration_since(*at).unwrap_or_default() >= USE_WRITE);
        if due {
            inner.records[i].last_used_at = Some(DateTime::<Utc>::from(now));
            let records = inner.records.clone();
            if let Err(e) = self.save(&records) {
                tracing::warn!("capture keys: {e}");
            }
            inner.last_write.insert(id, now);
        }
        Some(KeyView::from(&inner.records[i]))
    }

    /// Whether a key was paired with this extension id (the CORS preflight answers for those only).
    pub fn knows_extension(&self, extension_id: &str) -> bool {
        self.inner.lock().unwrap().records.iter().any(|r| r.extension_id == extension_id)
    }

    pub fn revoke(&self, id: &str) -> Result<bool, String> {
        let mut inner = self.inner.lock().unwrap();
        let next: Vec<Record> = inner.records.iter().filter(|r| r.id != id).cloned().collect();
        if next.len() == inner.records.len() {
            return Ok(false);
        }
        self.save(&next)?;
        inner.records = next;
        Ok(true)
    }
}

fn lock_left(inner: &Inner, now: SystemTime) -> Option<u64> {
    inner.locked_until.and_then(|t| t.duration_since(now).ok()).map(|d| d.as_secs().max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> (Keys, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Keys::load(dir.path().join("capture-keys.json")), dir)
    }
    const ID: &str = "fgpnachakbdlgiicefchelmchkodhplg";

    #[test]
    fn a_code_is_six_digits_for_two_minutes_and_one_use() {
        let (k, _d) = keys();
        let now = SystemTime::now();
        let (code, expires) = k.new_code(now).unwrap();
        assert!(code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()), "{code}");
        assert_eq!(expires, now + Duration::from_secs(120));
        assert!(k.pending(now).is_some() && k.pending(now + Duration::from_secs(121)).is_none());
        let (key, view) = k.pair(&format!(" {code} "), ID, "Brave", now + Duration::from_secs(5)).unwrap();
        assert!(key.starts_with("kc_") && key.len() == 67, "{key}");
        assert_eq!((view.name.as_str(), view.extension_id.as_str()), ("Brave", ID));
        assert_eq!(k.pair(&code, ID, "", now).unwrap_err(), PairError::Wrong, "used once");
        assert!(k.pending(now).is_none());
    }

    #[test]
    fn an_expired_code_and_a_wrong_one_answer_the_same() {
        let (k, _d) = keys();
        let now = SystemTime::now();
        let (code, _) = k.new_code(now).unwrap();
        assert_eq!(k.pair(&code, ID, "", now + Duration::from_secs(121)).unwrap_err(), PairError::Wrong);
        let (k2, _d2) = keys();
        assert_eq!(k2.pair("123456", ID, "", now).unwrap_err(), PairError::Wrong, "no code in force");
    }

    #[test]
    fn five_wrong_codes_lock_pairing_and_discard_the_code() {
        let (k, _d) = keys();
        let now = SystemTime::now();
        let (code, _) = k.new_code(now).unwrap();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..4 {
            assert_eq!(k.pair(wrong, ID, "", now).unwrap_err(), PairError::Wrong);
        }
        assert_eq!(k.pair(wrong, ID, "", now).unwrap_err(), PairError::Wrong, "the fifth");
        assert!(matches!(k.pair(&code, ID, "", now).unwrap_err(), PairError::Locked(s) if s > 290), "the right code does not pass during the lock");
        assert!(matches!(k.new_code(now).unwrap_err(), PairError::Locked(_)));
        let later = now + LOCK + Duration::from_secs(1);
        let (code, _) = k.new_code(later).unwrap();
        assert!(k.pair(&code, ID, "", later).is_ok(), "after the lock a new code works");
    }

    #[test]
    fn a_key_is_kept_hashed_listed_used_and_revoked() {
        let (k, d) = keys();
        let now = SystemTime::now();
        let (code, _) = k.new_code(now).unwrap();
        let (key, view) = k.pair(&code, ID, "Brave", now).unwrap();
        let text = std::fs::read_to_string(d.path().join("capture-keys.json")).unwrap();
        assert!(!text.contains(&key) && text.contains(&hash_of(&key)), "the file holds the hash only");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(d.path().join("capture-keys.json")).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(k.authenticate("kc_wrong", now).is_none() && k.authenticate("", now).is_none());
        assert_eq!(k.authenticate(&key, now).unwrap().id, view.id);
        assert!(k.list()[0].last_used_at.is_some());
        let again = Keys::load(d.path().join("capture-keys.json"));
        assert!(again.authenticate(&key, now).is_some(), "a restart keeps the keys");
        assert!(k.knows_extension(ID) && !k.knows_extension("other"));
        assert!(k.revoke(&view.id).unwrap() && !k.revoke(&view.id).unwrap());
        assert!(k.authenticate(&key, now).is_none() && k.list().is_empty());
        assert!(Keys::load(d.path().join("capture-keys.json")).list().is_empty());
    }

    #[test]
    fn ten_keys_at_most_and_a_damaged_file_is_set_aside() {
        let (k, d) = keys();
        let now = SystemTime::now();
        for _ in 0..MAX_KEYS {
            let (code, _) = k.new_code(now).unwrap();
            k.pair(&code, ID, "", now).unwrap();
        }
        let (code, _) = k.new_code(now).unwrap();
        assert_eq!(k.pair(&code, ID, "", now).unwrap_err(), PairError::Full);
        let path = d.path().join("capture-keys.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert!(Keys::load(&path).list().is_empty());
        assert!(path.with_extension("damaged").exists());
    }
}
