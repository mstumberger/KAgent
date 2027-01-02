//! Writing the archive (backup.md section 4, steps 3 to 6). Size and sum of an entry are taken from the bytes that go in.

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::Path;

use flate2::{write::GzEncoder, Compression};
use sha2::{Digest, Sha256};

use super::collect::{Found, Item, Kind};
use super::keys::FILE as KEYS;
use super::manifest::{Entry, EntryKind, Head, Left, Lists, Manifest, HEAD, MANIFEST};
use super::snapshot::{take, Content, Stop, Taken};

/// Hashes and counts what is read through it.
struct Summed<R> {
    from: R,
    sum: Sha256,
}

impl<R: Read> Read for Summed<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.from.read(buf)?;
        self.sum.update(&buf[..n]);
        Ok(n)
    }
}

pub fn hex(sum: impl AsRef<[u8]>) -> String {
    sum.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn header(size: u64, mode: u32, mtime: u64) -> tar::Header {
    let mut h = tar::Header::new_gnu();
    h.set_size(size);
    h.set_mode(mode);
    h.set_mtime(mtime);
    h.set_uid(0);
    h.set_gid(0);
    h
}

/// Write everything of `found` into `out`, and `keys` as the entry of the keyring; `work` is the private folder. What could not go in is added to
/// the lists. `out` comes back, flushed.
pub fn write<W: Write>(out: W, head: &Head, found: Found, keys: Option<Vec<u8>>, work: &Path, stop: &Stop) -> std::io::Result<(Manifest, W)> {
    let mut tar = tar::Builder::new(GzEncoder::new(BufWriter::new(out), Compression::default()));
    let now = head.created_at.timestamp().max(0) as u64;
    let text = serde_json::to_vec_pretty(head)?;
    tar.append_data(&mut header(text.len() as u64, 0o600, now), HEAD, text.as_slice())?;
    let mut lists = found.lists;
    let mut files = Vec::with_capacity(found.items.len());
    for item in &found.items {
        files.extend(one(&mut tar, item, &mut lists, work, stop)?);
    }
    if let Some(text) = keys {
        tar.append_data(&mut header(text.len() as u64, 0o600, now), KEYS, text.as_slice())?;
        files.push(Entry { path: KEYS.into(), kind: EntryKind::File, size: text.len() as u64, mode: 0o600, sha256: hex(Sha256::digest(&text)), target: None });
    }
    let manifest = Manifest { head: head.clone(), files, lists };
    let text = serde_json::to_vec(&manifest)?;
    tar.append_data(&mut header(text.len() as u64, 0o600, now), MANIFEST, text.as_slice())?;
    let out = tar.into_inner()?.finish()?.into_inner().map_err(|e| e.into_error())?;
    Ok((manifest, out))
}

fn one<W: Write>(tar: &mut tar::Builder<W>, item: &Item, lists: &mut Lists, work: &Path, stop: &Stop) -> std::io::Result<Option<Entry>> {
    if let Kind::Link(target) = &item.kind {
        let mut h = header(0, 0o777, item.mtime);
        h.set_entry_type(tar::EntryType::Symlink);
        // As written: `append_link` drops `//` and `.` parts. A name that does not fit the header field needs its long-name entry.
        if target.len() <= h.as_old().linkname.len() {
            h.set_link_name_literal(target)?;
            tar.append_data(&mut h, &item.path, std::io::empty())?;
        } else {
            tar.append_link(&mut h, &item.path, target)?;
        }
        return Ok(Some(Entry { path: item.path.clone(), kind: EntryKind::Link, size: 0, mode: 0o777, sha256: String::new(), target: Some(target.clone()) }));
    }
    let content = match take(item, work, stop)? {
        Taken::Content { content, blanked } => {
            if blanked {
                lists.blanked.push(item.path.clone());
            }
            content
        }
        Taken::Vanished => {
            lists.vanished.push(item.path.clone());
            return Ok(None);
        }
        Taken::Unreadable(why) => {
            lists.unreadable.push(Left::new(&item.path, &why));
            return Ok(None);
        }
    };
    let (size, sum) = match content {
        Content::Bytes(b) => (b.len() as u64, append(tar, item, b.len() as u64, b.as_slice())?),
        Content::Copy(path, size) => {
            let sum = append(tar, item, size, File::open(&path)?)?;
            std::fs::remove_file(&path)?;
            (size, sum)
        }
    };
    Ok(Some(Entry { path: item.path.clone(), kind: EntryKind::File, size, mode: item.mode, sha256: sum, target: None }))
}

fn append<W: Write>(tar: &mut tar::Builder<W>, item: &Item, size: u64, from: impl Read) -> std::io::Result<String> {
    let mut from = Summed { from, sum: Sha256::new() };
    tar.append_data(&mut header(size, item.mode, item.mtime), &item.path, &mut from)?;
    Ok(hex(from.sum.finalize()))
}
