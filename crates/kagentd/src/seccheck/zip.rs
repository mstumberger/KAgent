//! The archive of an export (security-checks.md section 20.4, rule E6; security work): a small writer of stored entries with their CRC-32,
//! a manifest of every entry, and a reading back of the bytes against it before they are handed over. Entry names are ours.

use std::collections::{BTreeMap, BTreeSet};

use flate2::Crc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MANIFEST: &str = "manifest.json";
pub const NAMED: [&str; 3] = ["report.md", "findings.json", "findings.csv"];

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const END_LEN: usize = 22;

/// One file of the archive: a name of `NAMED` or the 64 hex of its sha256.
pub struct Part {
    pub name: String,
    pub role: String,
    pub bytes: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Listed {
    name: String,
    bytes: usize,
    sha256: String,
    role: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    format_version: u32,
    tool_version: String,
    made_at: i64,
    entries: Vec<Listed>,
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn crc(bytes: &[u8]) -> u32 {
    let mut c = Crc::new();
    c.update(bytes);
    c.sum()
}

fn ours(name: &str) -> bool {
    NAMED.contains(&name) || name == MANIFEST || (name.len() == 64 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// The date and time of MS-DOS, as a zip header keeps them.
fn dos(at: i64) -> (u16, u16) {
    use chrono::{Datelike, Timelike};
    let t = chrono::DateTime::from_timestamp(at, 0).unwrap_or_default();
    let year = (t.year() - 1980).clamp(0, 127) as u32;
    let date = (year << 9) | (t.month() << 5) | t.day();
    let time = (t.hour() << 11) | (t.minute() << 5) | (t.second() / 2);
    (time as u16, date as u16)
}

fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Stored entries only. The caller keeps the whole well under 4 GiB and 65 535 entries.
fn write(files: &[(&str, &[u8])], at: i64) -> Vec<u8> {
    let (time, date) = dos(at);
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, bytes) in files {
        let (offset, sum, len) = (out.len() as u32, crc(bytes), bytes.len() as u32);
        // From "version needed" to "extra length", the same in both headers.
        let mut shared = Vec::new();
        for v in [20, 0, 0, time, date] {
            put16(&mut shared, v);
        }
        for v in [sum, len, len] {
            put32(&mut shared, v);
        }
        put16(&mut shared, name.len() as u16);
        put16(&mut shared, 0);
        put32(&mut out, LOCAL);
        out.extend_from_slice(&shared);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(bytes);
        put32(&mut central, CENTRAL);
        put16(&mut central, 20);
        central.extend_from_slice(&shared);
        // Comment length, disk, internal and external attributes.
        for v in [0, 0, 0] {
            put16(&mut central, v);
        }
        put32(&mut central, 0);
        put32(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
    }
    let (start, size) = (out.len() as u32, central.len() as u32);
    out.extend_from_slice(&central);
    put32(&mut out, END);
    for v in [0, 0, files.len() as u16, files.len() as u16] {
        put16(&mut out, v);
    }
    put32(&mut out, size);
    put32(&mut out, start);
    put16(&mut out, 0);
    out
}

fn take(bytes: &[u8], at: usize, len: usize) -> Result<&[u8], &'static str> {
    at.checked_add(len).and_then(|end| bytes.get(at..end)).ok_or("the archive ends too early")
}

fn get16(bytes: &[u8], at: usize) -> Result<usize, &'static str> {
    let b = take(bytes, at, 2)?;
    Ok(usize::from(u16::from_le_bytes([b[0], b[1]])))
}

fn get32(bytes: &[u8], at: usize) -> Result<u32, &'static str> {
    let b = take(bytes, at, 4)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Every entry by the central directory. Only the layout `write` makes is taken: entries one after the other from the first byte, the
/// directory after them, the end record last, and in both headers of an entry the same values, none that we do not write.
fn read(zip: &[u8]) -> Result<BTreeMap<&str, &[u8]>, &'static str> {
    let end = zip.len().checked_sub(END_LEN).ok_or("the archive has no end")?;
    if get32(zip, end)? != END {
        return Err("the archive has no end");
    }
    let (count, size, start) = (get16(zip, end + 10)?, get32(zip, end + 12)? as usize, get32(zip, end + 16)? as usize);
    if get16(zip, end + 4)? != 0 || get16(zip, end + 6)? != 0 || get16(zip, end + 8)? != count || start.checked_add(size) != Some(end) || get16(zip, end + 20)? != 0 {
        return Err("the end of the archive is damaged");
    }
    let (mut at, mut next) = (start, 0);
    let mut files = BTreeMap::new();
    for _ in 0..count {
        if get32(zip, at)? != CENTRAL {
            return Err("an entry of the directory is damaged");
        }
        // Version needed, flags, method, time, date, CRC, both sizes, the lengths of the name and of the extra field.
        let shared = take(zip, at + 6, 26)?;
        let (sum, len, name_len, offset) = (get32(zip, at + 16)?, get32(zip, at + 20)? as usize, get16(zip, at + 28)?, get32(zip, at + 42)? as usize);
        // Version made by and needed, flags, method, then extra, comment, disk and attributes.
        let fixed = get16(zip, at + 4)? == 20 && get16(zip, at + 6)? == 20 && get16(zip, at + 8)? == 0 && get16(zip, at + 10)? == 0;
        if !fixed || get32(zip, at + 24)? as usize != len || take(zip, at + 30, 12)?.iter().any(|b| *b != 0) {
            return Err("an entry of the directory is damaged");
        }
        let name = std::str::from_utf8(take(zip, at + 46, name_len)?).map_err(|_| "a name is not text")?;
        if offset != next {
            return Err("the entries do not follow one another");
        }
        if get32(zip, offset)? != LOCAL || take(zip, offset + 4, 26)? != shared || take(zip, offset + 30, name_len)? != name.as_bytes() {
            return Err("the two headers of an entry differ");
        }
        let data = take(zip, offset + 30 + name_len, len)?;
        if crc(data) != sum {
            return Err("the CRC of an entry does not match its bytes");
        }
        if !ours(name) || files.insert(name, data).is_some() {
            return Err("an entry has a name that is not ours");
        }
        if name.len() == 64 && sha(data) != name {
            return Err("an entry is not named by its hash");
        }
        next = offset + 30 + name_len + len;
        at += 46 + name_len;
    }
    if next != start || at != end {
        return Err("the entries do not follow one another");
    }
    Ok(files)
}

/// Reads the archive back: every entry is in the manifest with its size and sha256, and the manifest names nothing else.
pub fn check(zip: &[u8]) -> Result<(), &'static str> {
    let mut files = read(zip)?;
    let manifest = files.remove(MANIFEST).ok_or("the manifest is missing")?;
    let manifest: Manifest = serde_json::from_slice(manifest).map_err(|_| "the manifest is damaged")?;
    let mut named = BTreeSet::new();
    for one in &manifest.entries {
        let data = files.get(one.name.as_str()).ok_or("an entry of the manifest is missing")?;
        if data.len() != one.bytes || sha(data) != one.sha256 || !named.insert(one.name.as_str()) {
            return Err("an entry does not match the manifest");
        }
    }
    if named.len() != files.len() {
        return Err("an entry is not in the manifest");
    }
    Ok(())
}

/// The archive of `parts` with its manifest, read back before it is returned: a mismatch is an error and no bytes.
pub fn archive(parts: &[Part], made_at: i64, tool_version: &str) -> Result<Vec<u8>, &'static str> {
    archive_through(parts, made_at, tool_version, |_| {})
}

/// `between` is where a test damages the bytes: whatever happens to them between the writing and the reading back is seen.
fn archive_through(parts: &[Part], made_at: i64, tool_version: &str, between: impl FnOnce(&mut Vec<u8>)) -> Result<Vec<u8>, &'static str> {
    if parts.len() >= usize::from(u16::MAX) {
        return Err("too many files for one archive");
    }
    let entries = parts.iter().map(|p| Listed { name: p.name.clone(), bytes: p.bytes.len(), sha256: sha(&p.bytes), role: p.role.clone() }).collect();
    let manifest = serde_json::to_vec_pretty(&Manifest { format_version: 1, tool_version: tool_version.into(), made_at, entries }).map_err(|_| "the manifest could not be written")?;
    let mut files: Vec<(&str, &[u8])> = parts.iter().map(|p| (p.name.as_str(), p.bytes.as_slice())).collect();
    files.push((MANIFEST, &manifest));
    let mut zip = write(&files, made_at);
    between(&mut zip);
    check(&zip)?;
    Ok(zip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &str, bytes: &[u8]) -> Part {
        Part { name: name.into(), role: "report".into(), bytes: bytes.to_vec() }
    }

    fn built() -> Vec<u8> {
        archive(&[part("report.md", b"# the report\n"), part(&sha(b"seen"), b"seen"), part("findings.csv", b"")], 1_800_000_000, "0.0.3").unwrap()
    }

    fn at(zip: &[u8], what: &[u8]) -> usize {
        zip.windows(what.len()).position(|w| w == what).unwrap()
    }

    #[test]
    fn the_crc_is_the_one_of_zip() {
        assert_eq!(crc(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn a_flipped_byte_in_an_entry_or_in_the_manifest_is_seen() {
        let zip = built();
        assert_eq!(check(&zip), Ok(()));
        for what in [b"# the report".as_slice(), b"seen", b"\"formatVersion\"", b"\"sha256\""] {
            let mut bad = zip.clone();
            bad[at(&zip, what) + 2] ^= 1;
            assert!(check(&bad).is_err(), "{}", String::from_utf8_lossy(what));
        }
        for cut in [0, 10, zip.len() - 1] {
            assert!(check(&zip[..cut]).is_err(), "{cut}");
        }
    }

    /// Where the headers are: a local one before each entry, the directory and the end record.
    fn header_bytes(zip: &[u8]) -> Vec<usize> {
        let end = zip.len() - END_LEN;
        let (count, mut at) = (get16(zip, end + 10).unwrap(), get32(zip, end + 16).unwrap() as usize);
        let mut out: Vec<usize> = (at..zip.len()).collect();
        for _ in 0..count {
            let (name, offset) = (get16(zip, at + 28).unwrap(), get32(zip, at + 42).unwrap() as usize);
            out.extend(offset..offset + 30 + name);
            at += 46 + name;
        }
        out
    }

    #[test]
    fn a_flipped_bit_in_any_header_byte_is_seen() {
        let zip = built();
        let headers = header_bytes(&zip);
        assert!(headers.len() > 4 * (30 + 46) + END_LEN, "{}", headers.len());
        let unseen: Vec<usize> = headers.into_iter().filter(|&i| {
            let mut bad = zip.clone();
            bad[i] ^= 1;
            check(&bad).is_ok()
        }).collect();
        assert_eq!(unseen, Vec::<usize>::new());
        let mut longer = zip.clone();
        longer.push(0);
        assert!(check(&longer).is_err());
    }

    #[test]
    fn a_name_of_hex_is_the_hash_of_its_entry() {
        let name = sha(b"something else");
        let listed = Listed { name: name.clone(), bytes: 1, sha256: sha(b"x"), role: "proof".into() };
        let manifest = serde_json::to_vec(&Manifest { format_version: 1, tool_version: "x".into(), made_at: 0, entries: vec![listed] }).unwrap();
        assert_eq!(check(&write(&[(name.as_str(), b"x"), (MANIFEST, &manifest)], 0)), Err("an entry is not named by its hash"));
    }

    #[test]
    fn what_is_damaged_between_writing_and_reading_back_is_not_handed_over() {
        let parts = [part("report.md", b"# the report\n")];
        assert!(archive_through(&parts, 0, "x", |_| {}).is_ok());
        assert_eq!(archive_through(&parts, 0, "x", |zip| zip[40] ^= 1), Err("the CRC of an entry does not match its bytes"));
    }

    #[test]
    fn an_entry_that_is_not_what_the_manifest_says_is_refused_even_with_a_good_crc() {
        let listed = |name: &str, bytes: &[u8]| Listed { name: name.into(), bytes: bytes.len(), sha256: sha(bytes), role: "report".into() };
        let manifest = |entries| serde_json::to_vec(&Manifest { format_version: 1, tool_version: "x".into(), made_at: 0, entries }).unwrap();
        let other = manifest(vec![listed("report.md", b"what was meant")]);
        assert_eq!(check(&write(&[("report.md", b"something else"), (MANIFEST, &other)], 0)), Err("an entry does not match the manifest"));
        let none = manifest(vec![]);
        assert_eq!(check(&write(&[("report.md", b"x"), (MANIFEST, &none)], 0)), Err("an entry is not in the manifest"));
        assert_eq!(check(&write(&[(MANIFEST, &other)], 0)), Err("an entry of the manifest is missing"));
        assert_eq!(check(&write(&[("../report.md", b"x"), (MANIFEST, &none)], 0)), Err("an entry has a name that is not ours"));
        assert_eq!(check(&write(&[("report.md", b"x")], 0)), Err("the manifest is missing"));
    }
}
