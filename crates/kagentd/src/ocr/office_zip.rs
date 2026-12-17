//! A minimal reader of the zip a docx or an odt is (ocr.md section 12.9). It only finds named parts and inflates them, under limits made
//! against zip bombs: the number of entries, the size a part may inflate to, the ratio, and the real size read (never the header's word).
//! Nothing is extracted to a folder, so a name with `..` or an absolute path is only a name nobody asks for. Zip64, encryption and more
//! than one disk are refused (a text document is none of them). The file itself is at most 40 MB (`pdf::MAX_PDF_BYTES`).

use std::io::Read;

use flate2::read::DeflateDecoder;

/// More entries than this is not a text document.
pub const MAX_ENTRIES: usize = 10_000;
/// A part may inflate to this many bytes (the text of a long book is a few MB of XML).
pub const MAX_PART_BYTES: u64 = 32 * 1024 * 1024;
/// A part may inflate to at most this many times its compressed size: XML compresses 10 to 30 times, a bomb a thousand.
pub const MAX_RATIO: u64 = 250;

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
            entries.push(Entry { name: String::from_utf8_lossy(name).into_owned(), flags, method, csize: u64::from(csize), usize: u64::from(usize_), offset: u64::from(offset) });
            at += 46 + n + m + k;
        }
        Ok(Self { data, entries })
    }

    pub fn has(&self, name: &str) -> bool {
        self.entries.iter().any(|e| e.name == name)
    }

    /// The bytes of the part `name`, inflated under the limits, or an error that says which limit. `max` is the most it may be (and at most `MAX_PART_BYTES`).
    pub fn read(&self, name: &str, max: u64) -> Result<Vec<u8>, String> {
        let mut found = self.entries.iter().filter(|e| e.name == name);
        let e = found.next().ok_or_else(|| format!("the document has no {name}"))?;
        if found.next().is_some() {
            return Err(format!("the zip names {name} twice: refused"));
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
