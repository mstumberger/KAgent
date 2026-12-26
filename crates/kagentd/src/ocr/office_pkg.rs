//! The rules of an office package around its XML (office-documents.md sections 2, 4 to 6): the limits of the readers in one place, the notes
//! the answer's header carries, the counts of macro, embedded and external parts (never opened), the ODF manifest's encryption check, the
//! compound-file signature of an encrypted OOXML file, and labels made safe to print.

use kagent_core::safety::hidden_char;

use super::office_zip::{is_embedded, is_macro, never_inflated, Zip, MAX_TOTAL_BYTES};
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
    /// Relationships taken from one `.rels`, and sheets or slides listed.
    pub rels: usize,
    /// Sheets read in one call.
    pub sheets_per_call: usize,
    /// Slides read in one call.
    pub slides_per_call: usize,
    /// The edges of a sheet (Excel's own).
    pub max_rows: u64,
    pub max_cols: u64,
    /// Cells kept in one row before it is printed.
    pub row_cells: usize,
    /// Non-empty cells in one document.
    pub doc_cells: u64,
    /// Cells looked at in one call, written or not (the work budget: a refused cell costs little but still counts).
    pub cells_looked_at: u64,
    /// Characters of one cell (Excel's own).
    pub cell_chars: usize,
    /// Shared strings kept, and their bytes.
    pub shared_strings: usize,
    pub shared_bytes: usize,
    /// Styles (`xf`) and custom number formats taken.
    pub styles_xf: usize,
    pub num_fmts: usize,
    /// Comments per sheet or slide, and comment authors.
    pub comments: usize,
    pub authors: usize,
    /// Characters of the answer's text.
    pub output_chars: usize,
}

impl Limits {
    pub const DEFAULT: Limits = Limits {
        total_bytes: MAX_TOTAL_BYTES,
        rels: 10_000,
        sheets_per_call: 50,
        slides_per_call: 200,
        max_rows: 1_048_576,
        max_cols: 16_384,
        row_cells: 16_384,
        doc_cells: 200_000,
        cells_looked_at: 2_000_000,
        cell_chars: 32_767,
        shared_strings: 1_000_000,
        shared_bytes: 8 * 1024 * 1024,
        styles_xf: 65_536,
        num_fmts: 1_000,
        comments: 1_000,
        authors: 10_000,
        output_chars: super::office::MAX_CHARS,
    };
}

/// What the answer's header says besides the counts, in the order of office-documents.md section 2.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Notes {
    pub macros: bool,
    pub external: u64,
    pub embedded: u64,
    /// One line each: what a limit or a damaged part left out.
    pub left_out: Vec<String>,
    /// Where the text was cut and what to ask for next; always the last note.
    pub cut: Option<String>,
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
        out.extend(self.cut.iter().map(|l| format!("({l})")));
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

/// A name or an author from the file, safe on one line of the answer: `"` made `'`, at most 100 characters, and every control, invisible or
/// direction-changing character written as `U+XXXX` (`visible`), so it can neither break the line nor hide what it says.
pub fn safe_label(s: &str) -> String {
    let short: String = s.chars().take(100).map(|c| if c == '"' { '\'' } else { c }).collect();
    visible(&short, false)
}

thread_local! {
    /// Hidden characters `visible` wrote as `U+XXXX` on this thread since `read_package` began (a read runs on one thread), for its note.
    static SHOWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `text` with every control, invisible, bidirectional or tag character written as `U+XXXX`: the rule of `kagent_core::safety::shown`
/// (`hidden_char`), except that `keep_breaks` keeps a line break and a tab (the text of a document has lines and tabs). Counted for the note.
pub fn visible(text: &str, keep_breaks: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut n = 0usize;
    for c in text.chars() {
        if hidden_char(c) && !(keep_breaks && matches!(c, '\n' | '\t')) {
            out.push_str(&format!("U+{:04X}", c as u32));
            n += 1;
        } else {
            out.push(c);
        }
    }
    if n > 0 {
        SHOWN.with(|s| s.set(s.get().saturating_add(n)));
    }
    out
}

/// The hidden characters `visible` showed since the last call, and the count set back to 0.
pub fn take_shown() -> usize {
    SHOWN.with(|s| s.replace(0))
}

/// One relationship of a `.rels` part (OPC 6.5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rel {
    pub id: String,
    /// The `Type` URI; readers match its end (`/worksheet`).
    pub kind: String,
    pub target: String,
    /// `TargetMode="External"`: never resolved, never opened, only counted.
    pub external: bool,
}

/// The rels part of `dir/file.xml`: `dir/_rels/file.xml.rels`.
pub fn rels_part_of(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// The relationships of a `.rels` part, at most `limits.rels`; external ones are counted in `notes`.
pub fn rels(xml: &str, part: &str, limits: &Limits, notes: &mut Notes) -> Result<Vec<Rel>, String> {
    let mut out = Vec::new();
    let mut over = false;
    for event in Scanner::new(xml, MAX_DEPTH) {
        let Event::Start { name, attrs, .. } = event.map_err(|e| format!("{part}: {e}"))? else { continue };
        if local_name(name) != "Relationship" {
            continue;
        }
        let external = attrs.get("TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External"));
        if external {
            notes.external = notes.external.saturating_add(1);
        }
        if out.len() >= limits.rels {
            over = true;
            continue;
        }
        let (Some(id), Some(target)) = (attrs.get("Id"), attrs.get("Target")) else { continue };
        out.push(Rel { id, kind: attrs.get("Type").unwrap_or_default(), target, external });
    }
    if over {
        notes.left_out.push(format!("relationships past {} in {}: ignored", limits.rels, safe_label(part)));
    }
    Ok(out)
}

/// Where a relationship leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// An entry of the zip, by the name the zip writes.
    Part(String),
    /// Outside the package: never resolved.
    External,
    /// A macro or embedded part, or not XML: never read.
    NotReadable,
    /// Not an entry of the zip, or above the package root.
    Missing,
}

/// The part `rel` of `from` (a part name) leads to: a `/` target is from the root, any other from `from`'s folder; `.` dropped, `..` pops one
/// folder and past the root is missing. No percent-decoding (not confirmed in documentation whether real files need it).
pub fn target(zip: &Zip, from: &str, rel: &Rel) -> Target {
    if rel.external {
        return Target::External;
    }
    let mut path: Vec<&str> = Vec::new();
    let rest = match rel.target.strip_prefix('/') {
        Some(abs) => abs,
        None => {
            path.extend(from.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("").split('/').filter(|s| !s.is_empty()));
            rel.target.as_str()
        }
    };
    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if path.pop().is_none() {
                    return Target::Missing;
                }
            }
            s => path.push(s),
        }
    }
    let name = path.join("/");
    if never_inflated(&name) || !name.to_ascii_lowercase().ends_with(".xml") {
        return Target::NotReadable;
    }
    zip.find(&name).map_or(Target::Missing, |n| Target::Part(n.to_string()))
}
