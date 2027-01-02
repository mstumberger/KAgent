//! What a backup says about itself (backup.md section 2): a short head as the first entry, the full list as the last one.

use serde::{Deserialize, Serialize};

/// The newest format this version writes and reads. 1: the two folders. 2: day files of the time tracker beside them, under
/// `worklog/`, which a KAgent that knows only format 1 refuses as a name no backup has: so a backup gets 2 only when it holds such
/// files, and that KAgent says "use a newer one" instead.
pub const FORMAT: u32 = 2;

/// The format of a backup with these paths: the lowest that can say them.
pub fn format_of<'a>(mut paths: impl Iterator<Item = &'a str>) -> u32 {
    if paths.any(|p| p.starts_with("worklog/")) { 2 } else { 1 }
}
pub const HEAD: &str = "kagent-backup.json";
pub const MANIFEST: &str = "manifest.json";
/// The most of either that is read.
pub const HEAD_BYTES: u64 = 64 << 10;
pub const MANIFEST_BYTES: u64 = 512 << 20;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Head {
    pub format: u32,
    pub version: String,
    pub commit: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub with_keys: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    File,
    Link,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
    pub mode: u32,
    /// Of the content; empty for a link.
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Left {
    pub path: String,
    pub why: String,
}

impl Left {
    pub fn new(path: &str, why: &str) -> Self {
        Self { path: path.into(), why: why.into() }
    }
}

/// What is not in the backup, or not as it was.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Lists {
    pub left_out: Vec<Left>,
    /// Names the table does not know: they are in the backup.
    pub unknown: Vec<String>,
    /// Data that should be in it and is not.
    pub unreadable: Vec<Left>,
    /// Files whose keys were taken out.
    pub blanked: Vec<String>,
    pub fetch_again: Vec<String>,
    pub links_out: Vec<Left>,
    /// Deleted by KAgent while the backup was made.
    pub vanished: Vec<String>,
    /// The entries of the desktop keyring by kind and id, in a backup without keys: what is entered again after a restore. Never a value.
    pub keyring: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(flatten)]
    pub head: Head,
    pub files: Vec<Entry>,
    #[serde(flatten)]
    pub lists: Lists,
}
