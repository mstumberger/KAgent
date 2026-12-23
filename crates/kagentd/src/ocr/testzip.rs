//! Zips built in the tests (office-documents.md section 9): fixtures are made from bytes here, never committed as binaries.

use std::io::Write;

use flate2::write::DeflateEncoder;
use flate2::Compression;

/// One entry of a hostile zip: its packed bytes may be anything (`packed`), its flags and method any number.
pub struct ZipPart {
    pub name: Vec<u8>,
    pub data: Vec<u8>,
    pub deflate: bool,
    pub flags: u16,
    /// The method written in the headers (default: 8 when `deflate`, else 0).
    pub method: Option<u16>,
    /// Bytes written as the packed data instead of `data` packed (an invalid deflate stream, say); the sizes stay those of `data`.
    pub packed: Option<Vec<u8>>,
}

impl ZipPart {
    pub fn new(name: &str, data: &[u8], deflate: bool) -> Self {
        Self { name: name.as_bytes().to_vec(), data: data.to_vec(), deflate, flags: 0, method: None, packed: None }
    }
}

/// A zip with these parts: `(name, bytes, deflate)`. The sizes are the real ones unless a test then changes the header.
pub fn zip_of(parts: &[(&str, Vec<u8>, bool)]) -> Vec<u8> {
    zip_parts(&parts.iter().map(|(n, d, c)| ZipPart::new(n, d, *c)).collect::<Vec<_>>())
}

/// A zip of `parts` as they are given.
pub fn zip_parts(parts: &[ZipPart]) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for p in parts {
        let packed = match (&p.packed, p.deflate) {
            (Some(raw), _) => raw.clone(),
            (None, true) => {
                let mut e = DeflateEncoder::new(Vec::new(), Compression::best());
                e.write_all(&p.data).unwrap();
                e.finish().unwrap()
            }
            (None, false) => p.data.clone(),
        };
        let method: u16 = p.method.unwrap_or(if p.deflate { 8 } else { 0 });
        let offset = out.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        for field in [20u16, p.flags, method, 0, 0] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        for field in [0u32, packed.len() as u32, p.data.len() as u32] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        out.extend_from_slice(&(p.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&p.name);
        out.extend_from_slice(&packed);
        central.extend_from_slice(b"PK\x01\x02");
        for field in [20u16, 20, p.flags, method, 0, 0] {
            central.extend_from_slice(&field.to_le_bytes());
        }
        for field in [0u32, packed.len() as u32, p.data.len() as u32] {
            central.extend_from_slice(&field.to_le_bytes());
        }
        central.extend_from_slice(&(p.name.len() as u16).to_le_bytes());
        for field in [0u16, 0, 0, 0] {
            central.extend_from_slice(&field.to_le_bytes());
        }
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(&p.name);
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    out.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}
