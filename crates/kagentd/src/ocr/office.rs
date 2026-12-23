//! Office documents that are not PDFs (office-documents.md): read in this process (no helper program, nothing leaves the machine). The file is
//! a zip of XML parts. Limits against a zip bomb are in `office_zip`, against a hostile XML in `xml_scan`, the package rules in `office_pkg`.
//! The kind is told by the content, never by the name. `read_text` takes the kinds `Kind::offered` names; any other goes on as before.

use super::office_pkg::{odf_encrypted, package_notes, Limits, ODF_PASSWORD};
use super::office_xml::{self, Format};
use super::office_zip::{is_zip, Budget, Zip, MAX_PART_BYTES};

/// The text of one document is cut here (characters), as the tool says.
pub const MAX_CHARS: usize = 100_000;
/// The mimetype an odt text document starts with.
const ODT_MIME: &str = "application/vnd.oasis.opendocument.text";

/// The kinds of office document the reader knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Docx,
    Odt,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Docx => "docx",
            Kind::Odt => "odt",
        }
    }

    /// The kinds `read_text` answers for.
    pub fn offered(self) -> bool {
        matches!(self, Kind::Docx | Kind::Odt)
    }

    fn odf(self) -> bool {
        matches!(self, Kind::Odt)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct OfficeText {
    /// `docx`, `odt`, ...
    pub kind: &'static str,
    /// The note lines of the header (macros, external links, embedded objects, what a limit left out), each in parentheses.
    pub notes: Vec<String>,
    pub text: String,
    /// The text was cut at `MAX_CHARS` (a docx or an odt; the header says so).
    pub cut: bool,
}

/// The kind of the document in `zip`, by its parts: `None` for a zip that is none of them (a jar, a zip of photos).
fn detect(zip: &Zip) -> Option<Kind> {
    if zip.has("word/document.xml") {
        return Some(Kind::Docx);
    }
    if !zip.has("content.xml") {
        return None;
    }
    let mime = zip.read("mimetype", 256).ok()?;
    mime.starts_with(ODT_MIME.as_bytes()).then_some(Kind::Odt)
}

/// What `read_text` reads: the kinds it offers, under the default limits.
pub fn read_office(bytes: &[u8]) -> Result<Option<OfficeText>, String> {
    read_package(bytes, &Limits::DEFAULT, Kind::offered)
}

/// `Ok(None)`: the bytes are not a zip, a zip that is no office document, or one of a kind `accept` does not take. An error says why a zip is
/// refused (too many entries, damaged, a bomb, a password) or why a document is.
pub fn read_package(bytes: &[u8], limits: &Limits, accept: fn(Kind) -> bool) -> Result<Option<OfficeText>, String> {
    if !is_zip(bytes) {
        return Ok(None);
    }
    let zip = Zip::open(bytes)?;
    let Some(kind) = detect(&zip).filter(|k| accept(*k)) else {
        return Ok(None);
    };
    let mut budget = Budget::new(limits.total_bytes);
    let mut notes = package_notes(&zip);
    // An encrypted ODF file is a zip whose parts are encrypted bytes; the manifest says so and is never encrypted itself.
    if kind.odf() && zip.has("META-INF/manifest.xml") {
        let manifest = xml_part(&zip, "META-INF/manifest.xml", &mut budget)?;
        if odf_encrypted(manifest.as_deref().unwrap_or_default())? {
            return Err(ODF_PASSWORD.into());
        }
    }
    let (part, format) = match kind {
        Kind::Docx => ("word/document.xml", Format::Docx),
        Kind::Odt => ("content.xml", Format::Odt),
    };
    // Reopened for its errors: a document that is one but is damaged or too big says so.
    let (text, cut) = match xml_part(&zip, part, &mut budget)? {
        Some(xml) => office_xml::extract(&xml, format, MAX_CHARS)?,
        None => (String::new(), false),
    };
    notes.budget(budget.first_skipped.as_deref(), limits);
    Ok(Some(OfficeText { kind: kind.name(), notes: notes.lines(), text, cut }))
}

/// The part `name` as UTF-8 text under the budget (`None`: it did not fit). A byte order mark is left for the scanner.
pub fn xml_part(zip: &Zip, name: &str, budget: &mut Budget) -> Result<Option<String>, String> {
    let Some(bytes) = zip.read_counted(name, MAX_PART_BYTES, budget)? else { return Ok(None) };
    String::from_utf8(bytes).map(Some).map_err(|_| format!("{name} is not UTF-8 text"))
}
