//! A minimal reader of the zip an office document is (office-documents.md sections 4 and 6). It only finds named parts and inflates them, under
//! limits made against zip bombs: the number of entries, the size a part may inflate to, the ratio, the real size read (never the header's
//! word), and a budget for all the parts of one document. Names are lookup keys only, never paths: nothing is extracted. Still, a name that
//! would lead outside a folder (`..`, a leading `/`, `\`, a NUL, a drive letter) or two names that are the same part under ASCII
//! case-insensitive matching (OPC 6.2.2.3) refuse the file. Zip64, encryption and more than one disk are refused. Macro and embedded parts are
//! never inflated. The file itself is at most 40 MB (`pdf::MAX_PDF_BYTES`).

use std::collections::HashMap;
use std::io::Read;

use flate2::read::DeflateDecoder;
use kagent_core::safety::hidden_char;

use super::office_pkg::safe_label;

/// The longest name an entry may have, in bytes.
pub const MAX_NAME: usize = 1024;

/// More entries than this is not a text document.
pub const MAX_ENTRIES: usize = 10_000;
/// A part may inflate to this many bytes (the text of a long book is a few MB of XML).
pub const MAX_PART_BYTES: u64 = 32 * 1024 * 1024;
/// A part may inflate to at most this many times its compressed size: XML compresses 10 to 30 times, a bomb a thousand.
pub const MAX_RATIO: u64 = 250;
/// All the parts of one document together inflate to at most this many bytes.
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

struct Entry {
    name: String,
    flags: u16,
    method: u16,
    csize: u64,
    usize: u64,
    offset: u64,
}

pub struct Zip<'a> {
    data: &'a [u8],
    entries: Vec<Entry>,
    /// Each entry by its ASCII-lowercased name: a lookup costs the same whatever the number of entries.
    index: HashMap<String, usize>,
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// The bytes start like a zip (a local file header).
pub fn is_zip(head: &[u8]) -> bool {
    head.starts_with(b"PK\x03\x04")
}

impl<'a> Zip<'a> {
    /// The central directory of `data`, checked: where it is, how many entries it says and has, and that each is a plain entry.
    pub fn open(data: &'a [u8]) -> Result<Self, String> {
        let bad = |why: &str| format!("not a document KAgent can read: {why}");
        // The end record is in the last 22 bytes plus a comment of at most 65535.
        let from = data.len().saturating_sub(22 + 65_535);
        let eocd = (from..data.len().saturating_sub(21)).rev().find(|&i| data[i..].starts_with(b"PK\x05\x06")).ok_or_else(|| bad("the zip has no end record"))?;
        let (disk, cd_disk) = (u16_at(data, eocd + 4).unwrap_or(1), u16_at(data, eocd + 6).unwrap_or(1));
        let (count, total) = (u16_at(data, eocd + 8).ok_or_else(|| bad("the end record is cut"))?, u16_at(data, eocd + 10).unwrap_or(0));
        let (size, offset) = (u32_at(data, eocd + 12).unwrap_or(0), u32_at(data, eocd + 16).unwrap_or(0));
        if disk != 0 || cd_disk != 0 || count != total {
            return Err(bad("a zip in several parts"));
        }
        if count == 0xFFFF || size == 0xFFFF_FFFF || offset == 0xFFFF_FFFF {
            return Err(bad("a zip64 archive"));
        }
        if usize::from(count) > MAX_ENTRIES {
            return Err(bad(&format!("{count} entries (more than {MAX_ENTRIES})")));
        }
        let (start, end) = (offset as usize, offset as usize + size as usize);
        let cd = data.get(start..end).ok_or_else(|| bad("the directory is outside the file"))?;
        let mut entries = Vec::with_capacity(usize::from(count));
        let mut at = 0;
        for _ in 0..count {
            if cd.get(at..at + 4) != Some(b"PK\x01\x02") {
                return Err(bad("the directory is damaged"));
            }
            let (flags, method) = (u16_at(cd, at + 8).ok_or_else(|| bad("cut"))?, u16_at(cd, at + 10).ok_or_else(|| bad("cut"))?);
            let (csize, usize_, offset) = (u32_at(cd, at + 20).ok_or_else(|| bad("cut"))?, u32_at(cd, at + 24).ok_or_else(|| bad("cut"))?, u32_at(cd, at + 42).ok_or_else(|| bad("cut"))?);
            let (n, m, k) = (u16_at(cd, at + 28).ok_or_else(|| bad("cut"))? as usize, u16_at(cd, at + 30).unwrap_or(0) as usize, u16_at(cd, at + 32).unwrap_or(0) as usize);
            let name = cd.get(at + 46..at + 46 + n).ok_or_else(|| bad("a name is cut"))?;
            if outside(name) {
                return Err(bad("the zip has an entry named outside the document"));
            }
            // Office and LibreOffice never write either; a name like that is only there to reach the model.
            if n > MAX_NAME {
                return Err(bad(&format!("the zip has an entry whose name is longer than {MAX_NAME} bytes")));
            }
            if String::from_utf8_lossy(name).chars().any(hidden_char) {
                return Err(bad("the zip has an entry whose name holds a control, invisible or direction-changing character"));
            }
            entries.push(Entry { name: String::from_utf8_lossy(name).into_owned(), flags, method, csize: u64::from(csize), usize: u64::from(usize_), offset: u64::from(offset) });
            at += 46 + n + m + k;
        }
        same_part_twice(&entries)?;
        let index = entries.iter().enumerate().map(|(i, e)| (e.name.to_ascii_lowercase(), i)).collect();
        Ok(Self { data, entries, index })
    }

    /// The entry whose name is `name` under ASCII case-insensitive matching (there is at most one: `open` refused the rest).
    fn entry(&self, name: &str) -> Option<&Entry> {
        self.index.get(&name.to_ascii_lowercase()).and_then(|&i| self.entries.get(i))
    }

    pub fn has(&self, name: &str) -> bool {
        self.entry(name).is_some()
    }

    /// The name of the entry `name` as the zip writes it.
    pub fn find(&self, name: &str) -> Option<&str> {
        self.entry(name).map(|e| e.name.as_str())
    }

    /// Every entry's name, in the order of the directory.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// `read` under the document's `budget`: `Ok(None)` when the part (by its header's size) no longer fits, and then every later part too.
    pub fn read_counted(&self, name: &str, max: u64, budget: &mut Budget) -> Result<Option<Vec<u8>>, String> {
        // A part that breaks a rule of its own (a bomb, a password) is refused even when it would not fit the budget.
        let e = self.entry(name).ok_or_else(|| format!("the document has no {}", safe_label(name)))?;
        Self::check(e, name, max)?;
        if budget.first_skipped.is_some() || e.usize > budget.left {
            budget.first_skipped.get_or_insert_with(|| name.to_string());
            return Ok(None);
        }
        let out = self.read(name, max)?;
        budget.left = budget.left.saturating_sub(out.len() as u64);
        Ok(Some(out))
    }

    /// The rules a part's header must pass before anything of it is inflated.
    fn check(e: &Entry, name: &str, max: u64) -> Result<(), String> {
        let name = &safe_label(name);
        if never_inflated(&e.name) {
            return Err(format!("{name} is a macro or an embedded object: never read"));
        }
        let max = max.min(MAX_PART_BYTES);
        if e.flags & 1 != 0 {
            return Err("the document is encrypted (KAgent does not take passwords)".into());
        }
        if e.usize > max {
            return Err(format!("{name} inflates to {} MB; the limit is {} MB", e.usize / (1024 * 1024), max / (1024 * 1024)));
        }
        if e.method == 8 && e.csize > 0 && e.usize / e.csize > MAX_RATIO {
            return Err(format!("{name} inflates {} times (more than {MAX_RATIO}): it looks like a zip bomb, refused", e.usize / e.csize));
        }
        Ok(())
    }

    /// The bytes of the part `name`, inflated under the limits, or an error that says which limit. `max` is the most it may be (and at most `MAX_PART_BYTES`).
    pub fn read(&self, name: &str, max: u64) -> Result<Vec<u8>, String> {
        let e = self.entry(name).ok_or_else(|| format!("the document has no {}", safe_label(name)))?;
        Self::check(e, name, max)?;
        let name = &safe_label(name);
        let max = max.min(MAX_PART_BYTES);
        // The local header says how long its own name and extra field are; the data follows.
        let at = e.offset as usize;
        if self.data.get(at..at + 4) != Some(b"PK\x03\x04") {
            return Err(format!("the header of {name} is damaged"));
        }
        let skip = 30 + u16_at(self.data, at + 26).unwrap_or(0) as usize + u16_at(self.data, at + 28).unwrap_or(0) as usize;
        let raw = self.data.get(at + skip..at + skip + e.csize as usize).ok_or_else(|| format!("the data of {name} is cut"))?;
        let out = match e.method {
            0 => raw.to_vec(),
            8 => {
                // Whatever the header says, never more than `max` + 1 bytes are inflated: the +1 shows that the stream was longer.
                let mut out = Vec::new();
                DeflateDecoder::new(raw).take(max + 1).read_to_end(&mut out).map_err(|e| format!("{name} could not be inflated ({e})"))?;
                out
            }
            other => return Err(format!("{name} is packed by method {other}, which is not read")),
        };
        if out.len() as u64 > max {
            return Err(format!("{name} inflates to more than {} MB: refused", max / (1024 * 1024)));
        }
        if out.len() as u64 != e.usize {
            return Err(format!("{name} is {} bytes where its header says {}: refused", out.len(), e.usize));
        }
        Ok(out)
    }
}

/// What is left of the bytes all parts of one document may inflate to, and the first part that did not fit.
pub struct Budget {
    left: u64,
    pub first_skipped: Option<String>,
}

impl Budget {
    pub fn new(total: u64) -> Self {
        Self { left: total, first_skipped: None }
    }
}

/// A name that would lead outside a folder if it were ever a path: a leading `/`, a `\`, a NUL, a drive letter (APPNOTE 4.4.17.1) or a `..`
/// segment (KAgent's rule).
fn outside(name: &[u8]) -> bool {
    let drive = name.len() >= 2 && name[0].is_ascii_alphabetic() && name[1] == b':';
    name.first() == Some(&b'/') || name.contains(&b'\\') || name.contains(&0) || drive || name.split(|b| *b == b'/').any(|seg| seg == b"..")
}

/// Two entries that are one part under ASCII case-insensitive matching: sorted lowercased names, neighbours compared (n <= 10,000).
fn same_part_twice(entries: &[Entry]) -> Result<(), String> {
    let mut lower: Vec<(String, usize)> = entries.iter().enumerate().map(|(i, e)| (e.name.to_ascii_lowercase(), i)).collect();
    lower.sort_unstable();
    for pair in lower.windows(2) {
        if pair[0].0 == pair[1].0 {
            let (a, b) = (&entries[pair[0].1].name, &entries[pair[1].1].name);
            let (sa, sb) = (safe_label(a), safe_label(b));
            return Err(if a == b { format!("the zip names {sa} twice: refused") } else { format!("the zip names {sa} and {sb}, which are the same part: refused") });
        }
    }
    Ok(())
}

/// A macro project or script (`vbaProject.bin`, `vbaData.xml`, an ODF `Basic/` or `Scripts/` folder; the names are not confirmed in documentation).
pub fn is_macro(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with("vbaproject.bin") || n.ends_with("vbadata.xml") || n.starts_with("basic/") || n.starts_with("scripts/")
}

/// An embedded object (`xl/`, `ppt/` or `word/embeddings/`, an ODF `Object <n>/` folder; the names are not confirmed in documentation).
pub fn is_embedded(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["xl/embeddings/", "ppt/embeddings/", "word/embeddings/"].iter().any(|p| n.starts_with(p)) || (n.starts_with("object ") && n.contains('/'))
}

/// A part `Zip::read` never inflates, whoever asks.
pub fn never_inflated(name: &str) -> bool {
    is_macro(name) || is_embedded(name)
}
