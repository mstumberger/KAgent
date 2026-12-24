//! Office documents that are not PDFs (office-documents.md): read in this process (no helper program, nothing leaves the machine). The file is
//! a zip of XML parts. Limits against a zip bomb are in `office_zip`, against a hostile XML in `xml_scan`, the package rules in `office_pkg`.
//! The kind is told by the content, never by the name. `read_text` takes the kinds `Kind::offered` names; any other goes on as before.

use super::office_pkg::{odf_encrypted, package_notes, safe_label, take_shown, visible, Limits, Notes, ODF_PASSWORD};
use super::office_ods;
use super::office_odp;
use super::office_pptx;
use super::office_xlsx;
use super::office_xml::{self, Format};
use super::office_zip::{is_zip, Budget, Zip, MAX_PART_BYTES};

/// The text of one document is cut here (characters), as the tool says.
pub const MAX_CHARS: usize = 100_000;
/// The mimetype an odt text document starts with.
const ODT_MIME: &str = "application/vnd.oasis.opendocument.text";
/// The mimetype an ods spreadsheet starts with (not confirmed in documentation; by analogy with odt's).
const ODS_MIME: &str = "application/vnd.oasis.opendocument.spreadsheet";

/// The mimetype an odp presentation starts with (not confirmed in documentation; by analogy with odt's).
const ODP_MIME: &str = "application/vnd.oasis.opendocument.presentation";

/// The kinds of office document the reader knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Docx,
    Odt,
    Xlsx,
    Ods,
    Pptx,
    Odp,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Docx => "docx",
            Kind::Odt => "odt",
            Kind::Xlsx => "xlsx",
            Kind::Ods => "ods",
            Kind::Pptx => "pptx",
            Kind::Odp => "odp",
        }
    }

    /// The kinds `read_text` answers for: all six.
    pub fn offered(self) -> bool {
        matches!(self, Kind::Docx | Kind::Odt | Kind::Xlsx | Kind::Ods | Kind::Pptx | Kind::Odp)
    }

    fn odf(self) -> bool {
        matches!(self, Kind::Odt | Kind::Ods | Kind::Odp)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct OfficeText {
    /// `docx`, `odt`, ...
    pub kind: &'static str,
    /// The header's words after the kind: `document`, `workbook, 3 sheets (1 hidden)`.
    pub what: String,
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
    if zip.has("xl/workbook.xml") {
        return Some(Kind::Xlsx);
    }
    if zip.has("ppt/presentation.xml") {
        return Some(Kind::Pptx);
    }
    if !zip.has("content.xml") {
        return None;
    }
    let mime = zip.read("mimetype", 256).ok()?;
    if mime.starts_with(ODT_MIME.as_bytes()) {
        Some(Kind::Odt)
    } else if mime.starts_with(ODS_MIME.as_bytes()) {
        Some(Kind::Ods)
    } else if mime.starts_with(ODP_MIME.as_bytes()) {
        Some(Kind::Odp)
    } else {
        None
    }
}

/// What `read_text` reads: the kinds it offers, under the default limits. `pages`: the sheets or slides to read, by number.
pub fn read_office(bytes: &[u8], pages: Option<&[u32]>) -> Result<Option<OfficeText>, String> {
    read_package(bytes, &Limits::DEFAULT, pages, Kind::offered)
}

/// `Ok(None)`: the bytes are not a zip, a zip that is no office document, or one of a kind `accept` does not take. An error says why a zip is
/// refused (too many entries, damaged, a bomb, a password) or why a document is. `pages`: the sheets or slides to read, by number (all when
/// `None`); a docx or an odt has none.
pub fn read_package(bytes: &[u8], limits: &Limits, pages: Option<&[u32]>, accept: fn(Kind) -> bool) -> Result<Option<OfficeText>, String> {
    if !is_zip(bytes) {
        return Ok(None);
    }
    let zip = Zip::open(bytes)?;
    let Some(kind) = detect(&zip).filter(|k| accept(*k)) else {
        return Ok(None);
    };
    let mut budget = Budget::new(limits.total_bytes);
    take_shown();
    let mut notes = package_notes(&zip);
    // An encrypted ODF file is a zip whose parts are encrypted bytes; the manifest says so and is never encrypted itself.
    if kind.odf() && zip.has("META-INF/manifest.xml") {
        let manifest = xml_part(&zip, "META-INF/manifest.xml", &mut budget)?;
        if odf_encrypted(manifest.as_deref().unwrap_or_default())? {
            return Err(ODF_PASSWORD.into());
        }
    }
    let (what, text, cut) = match kind {
        Kind::Docx => text_document(&zip, "word/document.xml", Format::Docx, &mut budget, &mut notes)?,
        Kind::Odt => text_document(&zip, "content.xml", Format::Odt, &mut budget, &mut notes)?,
        Kind::Xlsx => {
            let (what, text) = office_xlsx::read(&zip, limits, pages, &mut budget, &mut notes)?;
            (what, text, false)
        }
        Kind::Ods => {
            let (what, text) = office_ods::read(&zip, limits, pages, &mut budget, &mut notes)?;
            (what, text, false)
        }
        Kind::Pptx => {
            let (what, text) = office_pptx::read(&zip, limits, pages, &mut budget, &mut notes)?;
            (what, text, false)
        }
        Kind::Odp => {
            let (what, text) = office_odp::read(&zip, limits, pages, &mut budget, &mut notes)?;
            (what, text, false)
        }
    };
    notes.budget(budget.first_skipped.as_deref(), limits);
    // The last step of every reader: nothing invisible, no direction change and no tag character reaches the model unmarked.
    let mut text = visible(&text, true);
    let mut cut = cut;
    if let Some((end, _)) = text.char_indices().nth(limits.output_chars) {
        text.truncate(end);
        if notes.cut.is_none() && matches!(kind, Kind::Docx | Kind::Odt) {
            cut = true;
        } else {
            notes.cut.get_or_insert_with(|| format!("cut at {} characters: the rest is not read", limits.output_chars));
        }
    }
    let shown = take_shown();
    if shown > 0 {
        notes.left_out.push(format!("{shown} hidden or direction-changing character{} shown as U+XXXX", if shown == 1 { "" } else { "s" }));
    }
    Ok(Some(OfficeText { kind: kind.name(), what, notes: notes.lines(), text, cut }))
}

/// A docx or an odt: one part of text, cut at `MAX_CHARS`.
fn text_document(zip: &Zip, part: &str, format: Format, budget: &mut Budget, notes: &mut Notes) -> Result<(String, String, bool), String> {
    // Reopened for its errors: a document that is one but is damaged or too big says so.
    let (text, cut, alternates) = match xml_part(zip, part, budget)? {
        Some(xml) => office_xml::extract_counted(&xml, format, MAX_CHARS)?,
        None => (String::new(), false, 0),
    };
    if alternates > 0 {
        notes.left_out.push(super::office_pptx::alternates_note(alternates));
    }
    Ok(("document".into(), text, cut))
}

/// The part `name` as UTF-8 text under the budget (`None`: it did not fit). A byte order mark is left for the scanner.
pub fn xml_part(zip: &Zip, name: &str, budget: &mut Budget) -> Result<Option<String>, String> {
    let Some(bytes) = zip.read_counted(name, MAX_PART_BYTES, budget)? else { return Ok(None) };
    String::from_utf8(bytes).map(Some).map_err(|_| format!("{} is not UTF-8 text", safe_label(name)))
}
