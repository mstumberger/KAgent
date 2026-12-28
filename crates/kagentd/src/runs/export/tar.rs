//! A minimal ustar writer (workflows.md section 33.5): regular files only, mode 0600, names of at most 100 bytes, through gzip. It takes
//! only what `scrub.rs` made.

use std::io::Write;

use flate2::write::GzEncoder;
use flate2::Compression;

use super::scrub::{CleanPath, Scrubbed};

const BLOCK: usize = 512;
const NAME: usize = 100;

/// A name is a relative path of plain parts: nothing in it leads out of the folder the archive is unpacked in.
fn check(name: &str) -> std::io::Result<()> {
    let plain = |part: &str| !part.is_empty() && part != "." && part != ".." && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    if name.len() > NAME {
        return Err(std::io::Error::other(format!("a name in the archive is over {NAME} bytes: {name}")));
    }
    if !name.split('/').all(plain) {
        return Err(std::io::Error::other(format!("a name the archive cannot hold: {name:?}")));
    }
    Ok(())
}

/// `value` as octal digits that fill `field` but for the NUL at its end.
fn octal(field: &mut [u8], value: u64) {
    let digits = field.len() - 1;
    let text = format!("{value:0digits$o}");
    field[..digits].copy_from_slice(&text.as_bytes()[text.len() - digits..]);
}

fn header(name: &str, size: usize, mtime: u64) -> [u8; BLOCK] {
    let mut h = [0u8; BLOCK];
    h[..name.len()].copy_from_slice(name.as_bytes());
    octal(&mut h[100..108], 0o600);
    octal(&mut h[108..116], 0);
    octal(&mut h[116..124], 0);
    octal(&mut h[124..136], size as u64);
    octal(&mut h[136..148], mtime);
    h[156] = b'0';
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    // The sum is taken with its own field as spaces.
    h[148..156].fill(b' ');
    let sum: u64 = h.iter().map(|b| u64::from(*b)).sum();
    octal(&mut h[148..155], sum);
    h
}

/// The `.tar.gz` of these files, each with the time `mtime` (seconds since 1970).
pub fn pack(files: &[(CleanPath, Scrubbed)], mtime: u64) -> std::io::Result<Vec<u8>> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    for (path, body) in files {
        let (name, bytes) = (path.as_str(), body.bytes());
        check(name)?;
        gz.write_all(&header(name, bytes.len(), mtime))?;
        gz.write_all(bytes)?;
        gz.write_all(&[0u8; BLOCK][..(BLOCK - bytes.len() % BLOCK) % BLOCK])?;
    }
    gz.write_all(&[0u8; 2 * BLOCK])?;
    gz.finish()
}

#[cfg(test)]
pub(super) mod tests {
    use std::io::Read;

    use super::*;
    use crate::runs::export::scrub::Scrubber;

    /// The whole archive, unpacked from gzip.
    pub(in crate::runs::export) fn gunzip(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(bytes).read_to_end(&mut out).unwrap();
        out
    }

    /// An own reader: the name and the content of each file, with the header's sum checked.
    pub(in crate::runs::export) fn unpack(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let tar = gunzip(bytes);
        assert_eq!(tar.len() % BLOCK, 0);
        let (mut at, mut out) = (0, Vec::new());
        let text = |f: &[u8]| String::from_utf8(f.iter().copied().take_while(|b| *b != 0).collect()).unwrap();
        while tar[at] != 0 {
            let h = &tar[at..at + BLOCK];
            let sum: u64 = h.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { u64::from(*b) }).sum();
            assert_eq!(u64::from_str_radix(text(&h[148..156]).trim(), 8).unwrap(), sum, "the header's sum");
            assert_eq!((&h[257..263], h[156]), (&b"ustar\0"[..], b'0'), "a regular ustar file");
            let size = usize::from_str_radix(&text(&h[124..136]), 8).unwrap();
            out.push((text(&h[..100]), tar[at + BLOCK..at + BLOCK + size].to_vec()));
            at += BLOCK + size.div_ceil(BLOCK) * BLOCK;
        }
        assert!(tar[at..].iter().all(|b| *b == 0) && tar.len() - at >= 2 * BLOCK, "two empty blocks end it");
        out
    }

    fn file(name: &str, text: &str) -> (CleanPath, Scrubbed) {
        let mut taken = Default::default();
        let mut scrubber = Scrubber::new(None, vec![]);
        let body = scrubber.text(text);
        let mut parts: Vec<&str> = name.split('/').collect();
        let last = parts.pop().unwrap();
        (scrubber.path(&parts, last, "", &mut taken), body)
    }

    #[test]
    fn what_is_written_is_read_back_and_a_block_long_file_has_no_padding() {
        let files = [file("run/a.txt", "one"), file("run/empty", ""), file("run/sub/block", &"x\n".repeat(256))];
        let read = unpack(&pack(&files, 1_700_000_000).unwrap());
        let want: Vec<(String, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str().to_string(), b.bytes().to_vec())).collect();
        assert_eq!(read, want);
    }

    #[test]
    fn a_name_of_100_bytes_works_and_a_longer_one_or_one_that_leaves_the_folder_is_an_error() {
        // With hyphens: a run of 32 letters would look like a key to the scrub.
        let long = format!("{}/{}/{}", "a-".repeat(16), "b-".repeat(16), "c-".repeat(17));
        assert_eq!(long.len(), 100);
        check(&long).unwrap();
        assert_eq!(unpack(&pack(&[file(&long, "x y")], 0).unwrap())[0].0, long);
        assert!(check(&format!("{long}d")).is_err());
        for bad in ["/etc/passwd", "../x", "a/../../x", "a//b", "a/.", "..", "", "a\0b", "a b"] {
            assert!(check(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_scrubber_makes_no_path_that_leaves_the_folder() {
        let mut taken = std::collections::BTreeSet::new();
        let mut scrubber = Scrubber::new(None, vec![]);
        for (folders, stem) in [(vec!["..", "."], ".."), (vec!["/etc", ""], "../../passwd"), (vec!["a/../b"], "..\\..\\x")] {
            let path = scrubber.path(&folders, stem, "", &mut taken);
            check(path.as_str()).unwrap_or_else(|e| panic!("{folders:?} {stem}: {e}"));
        }
        // Two names that come out the same are told apart.
        let a = scrubber.path(&["m"], "x y", ".txt", &mut taken);
        let b = scrubber.path(&["m"], "x?y", ".txt", &mut taken);
        assert_eq!((a.as_str(), b.as_str()), ("m/x_y.txt", "m/x_y-2.txt"));
    }
}
