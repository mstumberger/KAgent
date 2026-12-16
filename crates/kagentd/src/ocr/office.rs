//! Text documents that are not PDFs (ocr.md section 12.9): a docx or an odt, read in this process (no helper program, nothing leaves the
//! machine). The file is a zip; one part of it holds the text as XML. Limits against a zip bomb are in `office_zip`, against a hostile XML in
//! `office_xml`. Headers, footers, comments, footnotes, images and the text of tracked deletions are not read.

use super::office_xml::{self, Format};
use super::office_zip::{is_zip, Zip};

/// The text of one document is cut here (characters), as the tool says.
pub const MAX_CHARS: usize = 100_000;
/// The mimetype an odt text document starts with.
const ODT_MIME: &str = "application/vnd.oasis.opendocument.text";

#[derive(Debug, PartialEq, Eq)]
pub struct OfficeText {
    /// `docx` or `odt`.
    pub kind: &'static str,
    pub text: String,
    pub cut: bool,
}

/// `Ok(None)`: the bytes are not a zip, or a zip that is neither a docx nor an odt (a spreadsheet, a jar): not this reader's. An error
/// says why a zip is refused (too many entries, damaged, a bomb) or why a document is.
pub fn read_office(bytes: &[u8]) -> Result<Option<OfficeText>, String> {
    if !is_zip(bytes) {
        return Ok(None);
    }
    let zip = Zip::open(bytes)?;
    let (kind, part, format) = if zip.has("word/document.xml") {
        ("docx", "word/document.xml", Format::Docx)
    } else if zip.has("content.xml") && zip.read("mimetype", 256).is_ok_and(|m| m.starts_with(ODT_MIME.as_bytes())) {
        ("odt", "content.xml", Format::Odt)
    } else {
        return Ok(None);
    };
    // Reopened for its errors: a document that is one but is damaged or too big says so.
    let xml = zip.read(part, super::office_zip::MAX_PART_BYTES)?;
    let xml = std::str::from_utf8(&xml).map_err(|_| format!("{part} is not UTF-8 text"))?;
    let (text, cut) = office_xml::extract(xml, format, MAX_CHARS)?;
    Ok(Some(OfficeText { kind, text, cut }))
}
