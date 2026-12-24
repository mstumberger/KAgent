//! The git blob id of a file (datasets.md section 5): the only checksum the Hub's listing gives for a small file that is not in LFS (F16).
//! It is `hash("blob <len>\0" ++ bytes)`, SHA-1 for a 40-hex id and SHA-256 for a 64-hex id (the repository's object format, F16); the
//! formula itself is the one of `git hash-object` (U12: the Hub side is on the owner's checklist). Read in 1 MB steps, never whole.

use std::io::Read;
use std::path::Path;

use sha1::Sha1;
use sha2::{Digest, Sha256};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hashed<D: Digest>(mut h: D, path: &Path, len: u64) -> std::io::Result<String> {
    h.update(format!("blob {len}\0").as_bytes());
    let mut f = std::fs::File::open(path)?.take(len);
    let mut buf = vec![0u8; 1 << 20];
    let mut read = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        read += n as u64;
        h.update(&buf[..n]);
    }
    // A file that changed length while it was read is not the file that was measured.
    if read != len {
        return Err(std::io::Error::other("the file changed while it was read"));
    }
    Ok(hex(&h.finalize()))
}

/// The git blob id of the file at `path`, as lower-case hex of `hex_len` characters (40: SHA-1, 64: SHA-256; any other length is refused).
pub fn git_blob_id(path: &Path, hex_len: usize) -> std::io::Result<String> {
    let len = std::fs::metadata(path)?.len();
    match hex_len {
        40 => hashed(Sha1::new(), path, len),
        64 => hashed(Sha256::new(), path, len),
        n => Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("a git id has 40 or 64 hex characters, not {n}"))),
    }
}

/// Whether `s` is lower-case hex of exactly `len` characters.
pub fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
