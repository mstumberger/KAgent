//! The Hub's info and tree of a dataset (datasets.md section 3, steps 1, 2 and 5): the commit and the card's fields, and the listed files
//! with their sizes and checksums. The raw field names are not recorded (U5, U7): the parser takes `lfs.sha256`, and `lfs.oid` as
//! `sha256:<64 hex>` or `<64 hex>`; the blob id from `oid`, `blobId` or `blob_id`. Everything read is untrusted data.

use serde_json::Value;

use super::cells::clean_cut;
use super::types::CardFacts;
use super::{Error, API_PATH, MAX_ENTRIES, MAX_PAGES};
use crate::local_models::blob::is_hex;
use crate::local_models::hub::client::API_CAP;
use crate::local_models::hub::Hub;

/// One listed file of a tree page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub path: String,
    pub size: u64,
    /// The entry has an `lfs` object: only its SHA-256 counts.
    pub lfs: bool,
    pub sha256: Option<String>,
    pub blob: Option<String>,
    /// `lfs.size` and `size` were both given and differ.
    pub size_disagrees: bool,
}

/// A card value cut at 200 characters and cleaned; an empty one is none.
fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(|s| clean_cut(s, 200)).filter(|s| !s.trim().is_empty())
}

/// A string or a list of strings, at most 20 entries, each cut and cleaned.
fn list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::String(s)) => text(Some(&Value::String(s.clone()))).into_iter().collect(),
        Some(Value::Array(items)) => items.iter().filter_map(|i| text(Some(i))).take(20).collect(),
        _ => Vec::new(),
    }
}

/// The sentence of an info answer without a usable commit.
pub fn no_commit(repo: &str) -> String {
    format!("the Hub did not name the commit of {repo}: nothing is shown or downloaded")
}

/// The info call's answer: the commit (40 or 64 lower-case hex) and the card's facts.
pub fn parse_info(repo: &str, v: &Value) -> Result<(String, CardFacts), String> {
    let sha = v.get("sha").and_then(Value::as_str).filter(|s| is_hex(s, 40) || is_hex(s, 64)).ok_or_else(|| no_commit(repo))?;
    let card = v.get("cardData").filter(|c| c.is_object());
    let field = |name: &str| card.and_then(|c| c.get(name));
    // `gated` is false, "auto" or "manual" (F30, HHAPI); anything else is taken as gated, so the page says so.
    let gated = match v.get("gated") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => "no",
        Some(Value::String(s)) if s == "auto" => "auto",
        _ => "manual",
    };
    let facts = CardFacts {
        pretty_name: text(field("pretty_name")),
        licence: list(field("license")),
        licence_name: text(field("license_name")),
        licence_link: text(field("license_link")),
        languages: list(field("language")),
        tasks: list(field("task_categories")),
        size_categories: list(field("size_categories")),
        tags: list(field("tags")),
        gated: gated.into(),
        private: v.get("private").and_then(Value::as_bool).unwrap_or(false),
    };
    Ok((sha.to_string(), facts))
}

/// The SHA-256 of an `lfs` object: `sha256`, or `oid` as `sha256:<hex>` or `<hex>`.
fn lfs_sha(lfs: &Value) -> Option<String> {
    let raw = lfs.get("sha256").and_then(Value::as_str).or_else(|| lfs.get("oid").and_then(Value::as_str))?;
    let hex = raw.strip_prefix("sha256:").unwrap_or(raw);
    is_hex(hex, 64).then(|| hex.to_string())
}

/// One entry of a tree page; `None` for a folder or an entry without a path.
pub fn parse_entry(v: &Value) -> Option<TreeEntry> {
    let kind = v.get("type").and_then(Value::as_str).unwrap_or("file");
    if kind == "directory" {
        return None;
    }
    let path = v.get("path").and_then(Value::as_str)?.to_string();
    let size = v.get("size").and_then(Value::as_u64).unwrap_or(0);
    let lfs = v.get("lfs").filter(|l| l.is_object());
    let lfs_size = lfs.and_then(|l| l.get("size")).and_then(Value::as_u64);
    let blob = ["oid", "blobId", "blob_id"].iter().find_map(|k| v.get(*k).and_then(Value::as_str)).map(str::to_string);
    let size_disagrees = lfs_size.is_some_and(|n| v.get("size").is_some() && n != size);
    // A type other than a file is never offered: it keeps no checksum.
    let known = kind == "file";
    Some(TreeEntry {
        path,
        size: lfs_size.filter(|_| v.get("size").is_none()).unwrap_or(size),
        lfs: lfs.is_some(),
        sha256: lfs.and_then(lfs_sha).filter(|_| known),
        blob: blob.filter(|_| known),
        size_disagrees,
    })
}

/// The entries of one tree page (a JSON array).
pub fn parse_page(v: &Value) -> Result<Vec<TreeEntry>, String> {
    let items = v.as_array().ok_or("the Hub's file listing is not a list")?;
    Ok(items.iter().filter_map(parse_entry).collect())
}

/// `GET /api/datasets/<repo>`: the commit and the card (no `blobs=true`: files come from the tree).
pub async fn info(hub: &Hub, repo: &str) -> Result<(String, CardFacts), Error> {
    let v = hub.get_json(&format!("{API_PATH}/{repo}")).await.map_err(|e| Error::of_hub(repo, e))?;
    parse_info(repo, &v.value).map_err(Error::Upstream)
}

/// The tree at `rev` (a commit, or the converted branch written `refs%2Fconvert%2Fparquet`), recursive, page after page by the `Link`
/// header (U4): at most 10 pages and 10 000 entries; `true` when the listing was cut. A next page is followed only on the same address of
/// the Hub (the link is the Hub's answer, untrusted; a link starting with one `/` is read against the Hub's address first); a next link that
/// is not followed cuts the listing too, so a missing page is never shown as a complete list.
pub async fn tree(hub: &Hub, repo: &str, rev: &str) -> Result<(Vec<TreeEntry>, bool), Error> {
    let first = format!("{}{API_PATH}/{repo}/tree/{rev}?recursive=true", hub.base);
    let same_place = format!("{}{API_PATH}/{repo}/tree/{rev}?", hub.base);
    let (mut out, mut url, mut cut) = (Vec::new(), Some(first), false);
    for page in 0..=MAX_PAGES {
        let Some(at) = url.take() else { break };
        if page == MAX_PAGES {
            cut = true;
            break;
        }
        let answer = hub.get_json_capped(&at, API_CAP).await.map_err(|e| Error::of_hub(repo, e))?;
        for e in parse_page(&answer.value).map_err(|e| Error::Upstream(e.to_string()))? {
            if out.len() >= MAX_ENTRIES {
                cut = true;
                break;
            }
            out.push(e);
        }
        if cut {
            break;
        }
        url = match answer.next {
            None => None,
            Some(n) => {
                let n = if n.starts_with('/') && !n.starts_with("//") { format!("{}{n}", hub.base) } else { n };
                if !n.starts_with(&same_place) {
                    cut = true;
                    break;
                }
                Some(n)
            }
        };
    }
    Ok((out, cut))
}
