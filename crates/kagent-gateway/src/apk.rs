//! The app's APK that lies in the release (remote.md section 8.5): what may be offered to a Paired device, and how often.
//!
//! SECURITY: the file is bytes and never more. It is measured and hashed here, once, on the open file, and it is offered only while that file
//! is unchanged. Nothing a phone sends chooses a file. Who signed it is the sidecar's word; the app checks the signature itself.

use std::collections::{HashMap, VecDeque};
use std::fs::{File, Metadata};
use std::io::Read;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hyper::body::Bytes;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::time::Instant;

use crate::files::{open_plain, Unopened};

/// The names in `<release>/apk/`, as `scripts/install.sh` writes them.
pub const APK: &str = "kagent.apk";
pub const SIDECAR: &str = "kagent.json";
/// The largest APK that is offered.
pub const MOST: u64 = 200 * 1024 * 1024;
/// The largest sidecar that is read.
const MOST_SIDECAR: u64 = 4096;
/// Android's own limit for a version code.
const MOST_VERSION: u32 = 2_100_000_000;
/// Downloads of one device within an hour.
pub const PER_HOUR: usize = 10;
const HOUR: Duration = Duration::from_secs(3600);
const PIECE: usize = 1024 * 1024;

/// `kagent.json`, written by the owner's build step.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Sidecar {
    version_code: u32,
    version_name: String,
    commit: String,
    bytes: u64,
    sha256: String,
    signer_sha256: String,
}

/// What a phone is told of the APK.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Described {
    pub version_code: u32,
    pub version_name: String,
    pub bytes: u64,
    pub sha256: String,
    pub signer_sha256: String,
}

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Sidecar {
    fn read(bytes: &[u8]) -> Result<Self, String> {
        let s: Self = serde_json::from_slice(bytes).map_err(|e| format!("{SIDECAR} cannot be read: {e}"))?;
        let wrong = if !(1..=MOST_VERSION).contains(&s.version_code) {
            "versionCode"
        } else if !(1..=64).contains(&s.version_name.len()) || !s.version_name.bytes().all(|b| b.is_ascii_graphic()) {
            "versionName"
        } else if !is_hex(&s.commit, 40) {
            "commit"
        } else if !(1..=MOST).contains(&s.bytes) {
            "bytes"
        } else if !is_hex(&s.sha256, 64) {
            "sha256"
        } else if !is_hex(&s.signer_sha256, 64) {
            "signerSha256"
        } else {
            return Ok(s);
        };
        Err(format!("{SIDECAR} holds a {wrong} that is none"))
    }
}

/// The size of a file and its times of change, which the kernel keeps: the same, and nobody wrote to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp(u64, i64, i64, i64, i64);

impl Stamp {
    fn of(file: &File) -> std::io::Result<Self> {
        let m = file.metadata()?;
        Ok(Self(m.len(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()))
    }
}

/// An APK that passed every check, held open: what is served is what was hashed.
#[derive(Debug)]
pub struct Apk {
    pub described: Described,
    file: File,
    stamp: Stamp,
}

impl Apk {
    fn is_unchanged(&self) -> bool {
        Stamp::of(&self.file).is_ok_and(|now| now == self.stamp)
    }

    /// These bytes of the file. An error when it was changed since it was checked: asked after the read, so no changed byte passes.
    pub fn piece(&self, at: u64, length: usize) -> std::io::Result<Bytes> {
        let mut out = vec![0; length];
        self.file.read_exact_at(&mut out, at)?;
        match self.is_unchanged() {
            true => Ok(out.into()),
            false => Err(std::io::Error::other("the APK was changed")),
        }
    }
}

fn hash(file: &File, size: u64) -> std::io::Result<String> {
    let (mut sum, mut buf, mut at) = (Sha256::new(), vec![0; PIECE], 0);
    while at < size {
        let n = PIECE.min((size - at) as usize);
        file.read_exact_at(&mut buf[..n], at)?;
        sum.update(&buf[..n]);
        at += n as u64;
    }
    Ok(sum.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Of this user, and nobody else writes to it.
fn is_own(m: &Metadata, uid: u32) -> bool {
    m.uid() == uid && m.mode() & 0o022 == 0
}

/// A regular file of this user; `None` when it is not there.
fn open(folder: &Path, name: &str, uid: u32) -> Result<Option<File>, String> {
    let file = match open_plain(&folder.join(name)) {
        Ok(f) => f,
        Err(Unopened::Missing) => return Ok(None),
        Err(Unopened::Link) => return Err(format!("{name} is a link")),
        Err(Unopened::Unreadable) => return Err(format!("{name} cannot be read")),
    };
    let m = file.metadata().map_err(|_| format!("{name} cannot be read"))?;
    match m.is_file() && is_own(&m, uid) {
        true => Ok(Some(file)),
        false => Err(format!("{name} is not a file only its owner writes to")),
    }
}

/// The APK in `folder`, checked against its sidecar and against `commit` (the Gateway's own; `None`: built from none). `Ok(None)`: there is
/// none. `Err`: why it is not offered.
fn check(folder: &Path, commit: Option<&str>, uid: u32) -> Result<Option<Apk>, String> {
    match std::fs::symlink_metadata(folder) {
        Ok(m) if m.is_dir() && is_own(&m, uid) => {}
        Ok(_) => return Err("its folder is not one only its owner writes to".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("its folder cannot be read".into()),
    }
    let (sidecar, file) = match (open(folder, SIDECAR, uid)?, open(folder, APK, uid)?) {
        (None, None) => return Ok(None),
        (Some(sidecar), Some(file)) => (sidecar, file),
        (None, _) => return Err(format!("{SIDECAR} is missing")),
        (_, None) => return Err(format!("{APK} is missing")),
    };
    let mut text = Vec::new();
    sidecar.take(MOST_SIDECAR + 1).read_to_end(&mut text).map_err(|_| format!("{SIDECAR} cannot be read"))?;
    if text.len() as u64 > MOST_SIDECAR {
        return Err(format!("{SIDECAR} is too large"));
    }
    let said = Sidecar::read(&text)?;
    if !commit.is_some_and(|c| c.len() >= 12 && said.commit.starts_with(c)) {
        return Err("it was not built from the commit of this Gateway".into());
    }
    let unreadable = |_| format!("{APK} cannot be read");
    let stamp = Stamp::of(&file).map_err(unreadable)?;
    // Before a byte is read.
    if stamp.0 > MOST {
        return Err(format!("{APK} is larger than {MOST} bytes"));
    }
    if stamp.0 != said.bytes {
        return Err(format!("{APK} has not the size {SIDECAR} says"));
    }
    if hash(&file, stamp.0).map_err(unreadable)? != said.sha256 {
        return Err(format!("{APK} has not the SHA-256 {SIDECAR} says"));
    }
    let described = Described { version_code: said.version_code, version_name: said.version_name, bytes: said.bytes, sha256: said.sha256, signer_sha256: said.signer_sha256 };
    let apk = Apk { described, file, stamp };
    match apk.is_unchanged() {
        true => Ok(Some(apk)),
        false => Err(format!("{APK} was changed while it was read")),
    }
}

/// What the Gateway offers for as long as it runs. The downloads are counted here and not in the Remote session, which a phone can end.
#[derive(Default)]
pub struct Offer {
    apk: Option<Arc<Apk>>,
    /// When each device began its downloads of the last hour.
    begun: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl Offer {
    /// Look once, at the start. `folder`: `None` when the program does not run from an installed release.
    pub fn look(folder: Option<&Path>, commit: Option<&str>, uid: u32) -> Arc<Self> {
        let found = folder.map_or(Ok(None), |f| check(f, commit, uid));
        match &found {
            Ok(Some(apk)) => tracing::info!("the app {} ({}) is offered to the paired phones", apk.described.version_name, apk.described.version_code),
            Ok(None) => tracing::info!("no app update is offered: there is none in this release"),
            Err(why) => tracing::warn!("no app update is offered: {why}"),
        }
        Arc::new(Self { apk: found.ok().flatten().map(Arc::new), begun: Mutex::default() })
    }

    /// The APK, while its file is the one that was checked.
    pub fn apk(&self) -> Option<&Arc<Apk>> {
        self.apk.as_ref().filter(|a| a.is_unchanged())
    }

    /// `device` begins a download. `Err`: when it may again.
    pub fn begin(&self, device: &str, now: Instant) -> Result<(), Duration> {
        let mut begun = self.begun.lock().unwrap();
        begun.retain(|_, times| {
            times.retain(|at| now.saturating_duration_since(*at) < HOUR);
            !times.is_empty()
        });
        let times = begun.entry(device.to_string()).or_default();
        if let Some(first) = times.front().filter(|_| times.len() >= PER_HOUR) {
            return Err(HOUR - now.saturating_duration_since(*first));
        }
        times.push_back(now);
        Ok(())
    }
}
