//! What may be downloaded (datasets.md section 4, security work): a listed file is offered only when its name is one KAgent writes to
//! disk, its format is one KAgent reads, its size is within the caps and the listing gives a checksum for it. Everything else is listed as
//! not offered with the first reason that applies, word for word. A program, a pickle or an archive is never offered, whatever the viewer says.

use std::path::PathBuf;

use super::cells::escaped;
use super::listing::TreeEntry;
use super::types::{Format, HubDataFile, NotOffered};
use super::{GB, MAX_FILE};
use crate::local_models::blob::is_hex;
use crate::training::dataset_rows::MAX_JSON_FILE;

pub const NOT_A_NAME: &str = "not a name KAgent writes to disk";
pub const PROGRAM: &str = "a program: KAgent never runs anything from a dataset";
pub const PICKLE: &str = "may hold a pickle: KAgent never unpickles";
pub const ARCHIVE: &str = "an archive or compressed file: not unpacked in this version";
pub const OTHER: &str = "not a format KAgent reads (Parquet, JSON Lines, JSON); the converted Parquet may hold it";
pub const BIG_JSON: &str = "a .json file is read whole: above 16 MB it is not offered";
pub const TOO_BIG: &str = "above 5 GB: KAgent takes files up to 5 GB";
pub const NO_SUM: &str = "the Hub's listing gives no checksum for it";
pub const SIZES_DISAGREE: &str = "the Hub's listing disagrees on its size";
/// A converted file without a hash in the converted branch's tree (datasets.md section 3, step 5).
pub const NO_PUBLISHED_SUM: &str = "no published checksum";
pub const TWO_LISTINGS: &str = "the two listings of the Hub disagree on its size";

/// A listed path is shown at most this long.
const SHOWN_PATH: usize = 400;

/// Whether `path` is a name KAgent writes to disk: at most 8 parts and 400 characters, every part a safe name.
pub fn safe_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    path.chars().count() <= 400 && parts.len() <= 8 && parts.iter().all(|p| crate::local_models::library::safe_part(p).is_ok())
}

/// The relative path a checked listed path is written to (its parts as they are; `safe_path` held).
pub fn dest_rel(path: &str) -> Option<PathBuf> {
    safe_path(path).then(|| path.split('/').collect())
}

/// The format of an extension, or the reason it is not offered.
pub fn format_of(path: &str) -> Result<Format, &'static str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "parquet" => Ok(Format::Parquet),
        "jsonl" => Ok(Format::Jsonl),
        "json" => Ok(Format::Json),
        "py" | "sh" | "so" | "ipynb" | "exe" | "bat" => Err(PROGRAM),
        "pkl" | "pickle" | "pt" | "pth" | "bin" | "ckpt" | "npy" | "npz" | "joblib" => Err(PICKLE),
        "zip" | "tar" | "gz" | "tgz" | "zst" | "bz2" | "xz" | "lz4" | "7z" => Err(ARCHIVE),
        _ => Err(OTHER),
    }
}

/// A listed path as the page shows it: hidden characters escaped, and a line break or a tab too (a name is one line), cut at 400 characters.
pub fn shown_path(path: &str) -> String {
    let (text, _) = escaped(path, SHOWN_PATH);
    text.replace('\n', "\\u{000A}").replace('\t', "\\u{0009}")
}

fn refused(e: &TreeEntry, reason: &str) -> NotOffered {
    NotOffered { path: shown_path(&e.path), size: e.size, reason: reason.to_string() }
}

/// A listed file of the repository, offered or not.
pub fn classify(e: &TreeEntry) -> Result<HubDataFile, NotOffered> {
    if !safe_path(&e.path) {
        return Err(refused(e, NOT_A_NAME));
    }
    let format = format_of(&e.path).map_err(|why| refused(e, why))?;
    if format == Format::Json && e.size > MAX_JSON_FILE {
        return Err(refused(e, BIG_JSON));
    }
    if e.size > MAX_FILE {
        return Err(refused(e, TOO_BIG));
    }
    if e.size_disagrees {
        return Err(refused(e, SIZES_DISAGREE));
    }
    let sha256 = e.sha256.clone().filter(|s| is_hex(s, 64));
    let blob = if e.lfs { None } else { e.blob.clone().filter(|b| is_hex(b, 40) || is_hex(b, 64)) };
    if (e.lfs && sha256.is_none()) || (!e.lfs && blob.is_none()) {
        return Err(refused(e, NO_SUM));
    }
    Ok(HubDataFile { path: e.path.clone(), size: e.size, sha256, blob, format, config: None, split: None })
}

/// A file of the converted branch: `<config>/<split>/<n>.parquet` (F45, F49), offered only with its SHA-256 (the LFS hash of that branch's
/// tree); the config and the split come from its path.
pub fn classify_converted(e: &TreeEntry) -> Result<HubDataFile, NotOffered> {
    let mut f = classify(e).map_err(|n| if n.reason == NO_SUM { refused(e, NO_PUBLISHED_SUM) } else { n })?;
    let parts: Vec<&str> = e.path.split('/').collect();
    if f.format != Format::Parquet || parts.len() != 3 {
        return Err(refused(e, OTHER));
    }
    if f.sha256.is_none() {
        return Err(refused(e, NO_PUBLISHED_SUM));
    }
    f.config = Some(parts[0].to_string());
    f.split = Some(parts[1].to_string());
    Ok(f)
}

/// Whether a root file is the card (`README.md`) or a licence file (`LICENSE`, `LICENCE`, `COPYING`, bare or `.md` or `.txt`, any case):
/// fetched with the data and copied beside the rows, never offered as data (datasets.md section 6).
pub fn card_or_licence(path: &str) -> bool {
    let up = path.to_uppercase();
    path == "README.md" || ["LICENSE", "LICENCE", "COPYING"].iter().any(|b| up == *b || up == format!("{b}.MD") || up == format!("{b}.TXT"))
}

/// Whether a root file is a licence file of at most 1 MB.
pub fn licence_file(path: &str, size: u64) -> bool {
    path != "README.md" && card_or_licence(path) && size <= super::LICENCE_CAP
}

/// `n` bytes in GB with one decimal, for the sentences.
pub fn gb(n: u64) -> String {
    format!("{:.1}", n as f64 / GB as f64)
}
