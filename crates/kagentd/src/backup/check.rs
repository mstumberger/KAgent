//! Reading a backup back (backup.md section 4, step 7): every byte of it, against its own list.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};

use super::collect::open;
use super::manifest::{EntryKind, Head, Manifest, FORMAT, HEAD, HEAD_BYTES, MANIFEST, MANIFEST_BYTES};
use super::snapshot::Stop;
use super::write::hex;

fn archive(path: &Path) -> Result<tar::Archive<GzDecoder<BufReader<File>>>, String> {
    let file = open(path).map_err(|e| format!("cannot be read: {e}"))?;
    Ok(tar::Archive::new(GzDecoder::new(BufReader::new(file))))
}

fn damaged(e: std::io::Error) -> String {
    format!("the file is damaged or cut off: {e}")
}

/// The first entry: which KAgent made it, and when. Nothing else is read.
pub fn head(path: &Path) -> Result<Head, String> {
    let mut a = archive(path)?;
    let mut entries = a.entries().map_err(damaged)?;
    let first = entries.next().ok_or("it is empty")?.map_err(|_| "it is not a backup of KAgent".to_string())?;
    if first.path_bytes().as_ref() != HEAD.as_bytes() || first.size() > HEAD_BYTES {
        return Err("it is not a backup of KAgent".into());
    }
    let head: Head = serde_json::from_reader(first.take(HEAD_BYTES)).map_err(|_| "it is not a backup of KAgent".to_string())?;
    if head.format != FORMAT {
        return Err(format!("it has format {}, this KAgent reads format {FORMAT}: use the KAgent that made it, or a newer one", head.format));
    }
    Ok(head)
}

struct Seen {
    kind: EntryKind,
    size: u64,
    sha256: String,
    target: Option<String>,
}

/// Read all of it and compare. `Err`: what is wrong, at most 20 lines.
pub fn verify(path: &Path, stop: &Stop) -> Result<Manifest, Vec<String>> {
    let one = |e: String| vec![e];
    let head = head(path).map_err(one)?;
    let mut a = archive(path).map_err(one)?;
    let (mut seen, mut manifest, mut wrong) = (HashMap::<String, Seen>::new(), None::<Manifest>, Vec::new());
    for (i, entry) in a.entries().map_err(|e| one(damaged(e)))?.enumerate() {
        stop.check().map_err(|e| one(e.to_string()))?;
        let mut entry = entry.map_err(|e| one(damaged(e)))?;
        let name = String::from_utf8(entry.path_bytes().into_owned()).map_err(|_| one("an entry has a name that cannot be read".into()))?;
        if manifest.is_some() {
            wrong.push(format!("{name}: stands after the list"));
            continue;
        }
        if i == 0 {
            continue;
        }
        if name == MANIFEST {
            let found = serde_json::from_reader(BufReader::new((&mut entry).take(MANIFEST_BYTES)));
            manifest = Some(found.map_err(|e| one(format!("its list cannot be read: {e}")))?);
            continue;
        }
        let kind = match entry.header().entry_type() {
            tar::EntryType::Regular => EntryKind::File,
            tar::EntryType::Symlink => EntryKind::Link,
            _ => {
                wrong.push(format!("{name}: an entry of a kind KAgent does not write"));
                continue;
            }
        };
        let target = entry.link_name_bytes().filter(|_| kind == EntryKind::Link).map(|t| String::from_utf8_lossy(&t).into_owned());
        let (mut sum, mut size, mut buf) = (Sha256::new(), 0u64, vec![0u8; 64 << 10]);
        loop {
            let n = entry.read(&mut buf).map_err(|e| one(damaged(e)))?;
            if n == 0 {
                break;
            }
            sum.update(&buf[..n]);
            size += n as u64;
        }
        let sha256 = if kind == EntryKind::File { hex(sum.finalize()) } else { String::new() };
        if seen.insert(name.clone(), Seen { kind, size, sha256, target }).is_some() {
            wrong.push(format!("{name}: stands in it twice"));
        }
    }
    // To the end of the stream: the sum gzip keeps is compared there.
    std::io::copy(&mut a.into_inner(), &mut std::io::sink()).map_err(|e| one(damaged(e)))?;
    let manifest = manifest.ok_or_else(|| one("the list at its end is missing: the file is cut off".into()))?;
    if manifest.head != head {
        wrong.push("its head and its list do not belong together".into());
    }
    for f in &manifest.files {
        match seen.remove(&f.path) {
            None => wrong.push(format!("{}: is missing", f.path)),
            Some(s) if s.kind != f.kind || s.size != f.size || s.sha256 != f.sha256 || s.target != f.target => wrong.push(format!("{}: is not what was saved", f.path)),
            Some(_) => {}
        }
    }
    let mut extra: Vec<String> = seen.into_keys().map(|n| format!("{n}: is not on its list")).collect();
    extra.sort();
    wrong.extend(extra);
    if wrong.is_empty() {
        return Ok(manifest);
    }
    let more = wrong.len().saturating_sub(20);
    wrong.truncate(20);
    if more > 0 {
        wrong.push(format!("and {more} more"));
    }
    Err(wrong)
}

/// Whether the audit log in the backup is one unbroken chain: unpacked into the private folder, by its own check.
pub fn audit_chain(path: &Path, work: &Path) -> Result<usize, String> {
    let dir = work.join("audit");
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let mut a = archive(path)?;
    for entry in a.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        // One plain name of the audit log, nothing with a folder in it.
        let Some(name) = name.strip_prefix("data/").filter(|n| n.starts_with("audit") && n.ends_with(".jsonl") && !n.contains('/')) else { continue };
        let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(name)).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(damaged)?;
    }
    let said = kagent_core::audit::verify(&dir.join("audit.jsonl")).map_err(|(line, why)| format!("line {line}: {why}"));
    let _ = std::fs::remove_dir_all(&dir);
    said
}
