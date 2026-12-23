//! The rules of an office package around its XML (office-documents.md sections 2, 4 to 6): the limits of the readers in one place, the notes
//! the answer's header carries, the counts of macro, embedded and external parts (never opened), the ODF manifest's encryption check, the
//! compound-file signature of an encrypted OOXML file, and labels made safe to print.

use super::office_zip::{is_embedded, is_macro, Zip, MAX_TOTAL_BYTES};
use super::xml_scan::{local_name, Event, Scanner, MAX_DEPTH};

/// The first bytes of a compound file (CFB): what an encrypted OOXML file and an old binary .doc, .xls or .ppt are. The signature is the
/// well-known one, not confirmed in documentation (MS-CFB section 2.2 was not read).
pub const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// The refusal of an encrypted ODF file.
pub const ODF_PASSWORD: &str = "the document is password-protected: KAgent does not take passwords for office documents";

/// The numbers of office-documents.md section 4 that the readers check. A test uses small ones to prove a guard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// All the parts of one document inflate to at most this many bytes.
    pub total_bytes: u64,
}

impl Limits {
    pub const DEFAULT: Limits = Limits { total_bytes: MAX_TOTAL_BYTES };
}

/// What the answer's header says besides the counts, in the order of office-documents.md section 2.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Notes {
    pub macros: bool,
    pub external: u64,
    pub embedded: u64,
    /// One line each: what a limit or a damaged part left out.
    pub left_out: Vec<String>,
}

impl Notes {
    /// The note lines, each in parentheses.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.macros {
            out.push("(macros are in the file: not read and never run)".to_string());
        }
        if self.external > 0 {
            out.push(format!("({} external link{}: not followed)", self.external, plural(self.external)));
        }
        if self.embedded > 0 {
            out.push(format!("({} embedded object{}: not opened)", self.embedded, plural(self.embedded)));
        }
        out.extend(self.left_out.iter().map(|l| format!("({l})")));
        out
    }

    /// The budget's first part that did not fit, said once.
    pub fn budget(&mut self, first_skipped: Option<&str>, limits: &Limits) {
        if let Some(part) = first_skipped {
            let t = limits.total_bytes;
            let size = if t >= 1024 * 1024 { format!("{} MB", t / (1024 * 1024)) } else { format!("{} KB", t / 1024) };
            self.left_out.push(format!("{} and what follows: not read: the parts of one document inflate to at most {size}", safe_label(part)));
        }
    }
}

fn plural(n: u64) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// The macro, embedded and external-link entries of the zip, counted from their names only: none of them is ever inflated. An ODF object is
/// a folder (`Object 1/content.xml`, `Object 1/styles.xml`): counted once.
pub fn package_notes(zip: &Zip) -> Notes {
    let mut notes = Notes::default();
    let mut odf_objects: Vec<String> = Vec::new();
    for name in zip.names().filter(|n| !n.ends_with('/')) {
        let lower = name.to_ascii_lowercase();
        if is_macro(name) {
            notes.macros = true;
        } else if is_embedded(name) {
            if lower.starts_with("object ") {
                let folder = lower.split('/').next().unwrap_or_default().to_string();
                if !odf_objects.contains(&folder) {
                    odf_objects.push(folder);
                    notes.embedded += 1;
                }
            } else {
                notes.embedded += 1;
            }
        } else if lower.starts_with("xl/externallinks/") && !lower.contains("/_rels/") {
            notes.external += 1;
        }
    }
    notes
}

/// The ODF manifest marks an encrypted entry (`manifest:encryption-data`, ODF 1.3 Part 2). The manifest itself is never encrypted, so it can be
/// read to find out; a DTD in it refuses the file like in any part.
pub fn odf_encrypted(manifest: &str) -> Result<bool, String> {
    for event in Scanner::new(manifest, MAX_DEPTH) {
        if let Event::Start { name, .. } = event.map_err(|e| format!("META-INF/manifest.xml: {e}"))? {
            if local_name(name) == "encryption-data" {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// A name or an author from the file, safe on one line of the answer: control characters removed, `"` made `'`, at most 100 characters.
pub fn safe_label(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).map(|c| if c == '"' { '\'' } else { c }).take(100).collect()
}
