//! The text of a docx or an odt from its XML (ocr.md section 12.9), by one pass over the tags, with no XML library and so nothing that
//! could fetch or expand anything: a `<!DOCTYPE` or an `<!ENTITY` refuses the part, only the five predefined entities and numeric
//! references are decoded and any other `&name;` stays as the text it is, the depth is limited, and the text read is cut at a size. The
//! words in the XML are data, never instructions: the caller fences them.

pub use super::xml_scan::MAX_DEPTH;
use super::xml_scan::{Attrs, Event, Scanner};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Docx,
    Odt,
}

/// Elements whose whole content is left out: a docx's fallback copy of a text box (the same words are in the choice), and an odt's
/// comments, tracked deletions, footnote numbers and styles.
fn skipped(name: &str, f: Format) -> bool {
    match f {
        Format::Docx => matches!(name, "mc:Fallback" | "w:del" | "w:instrText" | "w:pPrChange" | "w:rPrChange"),
        Format::Odt => matches!(name, "office:annotation" | "text:tracked-changes" | "text:note-citation" | "office:automatic-styles" | "office:styles" | "office:font-face-decls" | "office:scripts"),
    }
}

/// The text of `xml` and whether it was cut at `cap` characters.
pub fn extract(xml: &str, f: Format, cap: usize) -> Result<(String, bool), String> {
    let mut out = String::new();
    // `skip`: how many elements deep inside a left-out element the pass is (0: not in one).
    let (mut skip, mut text_depth, mut cell) = (0usize, 0usize, 0usize);
    let mut cut = false;
    for event in Scanner::new(xml, MAX_DEPTH) {
        // Characters are at most 4 bytes: past that the text is already longer than the cap, and the rest is not read.
        if out.len() > cap.saturating_mul(4) {
            cut = true;
            break;
        }
        match event? {
            Event::Text(t) => {
                // A text node is decoded only up to the cap (in bytes, characters are at most 4): a huge one is never copied whole.
                if skip == 0 && text_depth > 0 && t.push_capped(&mut out, cap.saturating_mul(4).saturating_add(4)) {
                    cut = true;
                }
            }
            Event::End { name } => {
                if skip > 0 {
                    skip -= 1;
                } else {
                    end_tag(name, f, &mut out, &mut text_depth, &mut cell);
                }
            }
            Event::Start { name, attrs, empty } => {
                if skip > 0 {
                    skip += usize::from(!empty);
                } else if skipped(name, f) && !empty {
                    skip = 1;
                } else {
                    start_tag(name, &attrs, f, &mut out, &mut text_depth, &mut cell, empty);
                }
            }
        }
    }
    let (text, more) = tidy(&out, cap);
    Ok((text, cut || more))
}

fn start_tag(name: &str, attrs: &Attrs, f: Format, out: &mut String, text: &mut usize, cell: &mut usize, selfclose: bool) {
    // A paragraph inside a paragraph (a footnote's body, a text box) starts its own line.
    if f == Format::Odt && matches!(name, "text:p" | "text:h") && *text > 0 && !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    match (f, name) {
        (Format::Docx, "w:t") | (Format::Odt, "text:p" | "text:h") if !selfclose => *text += 1,
        (Format::Docx, "w:tab") | (Format::Odt, "text:tab") => out.push('\t'),
        (Format::Docx, "w:br" | "w:cr") | (Format::Odt, "text:line-break") => out.push('\n'),
        (Format::Docx, "w:noBreakHyphen") => out.push('-'),
        (Format::Odt, "text:s") => out.push_str(&" ".repeat(spaces(attrs))),
        (Format::Docx, "w:tc") | (Format::Odt, "table:table-cell") if !selfclose => *cell += 1,
        _ => {}
    }
}

/// The spaces of an odt `text:s` (`text:c`, default 1), at most 100.
pub fn spaces(attrs: &Attrs) -> usize {
    attrs.get("text:c").and_then(|c| c.parse::<usize>().ok()).unwrap_or(1).min(100)
}

fn end_tag(name: &str, f: Format, out: &mut String, text: &mut usize, cell: &mut usize) {
    match (f, name) {
        (Format::Docx, "w:t") => *text = text.saturating_sub(1),
        (Format::Docx, "w:p") | (Format::Odt, "text:p" | "text:h") => {
            if f == Format::Odt {
                *text = text.saturating_sub(1);
            }
            // A paragraph in a table cell stays on the cell's line.
            out.push(if *cell > 0 { ' ' } else { '\n' });
        }
        (Format::Docx, "w:tc") | (Format::Odt, "table:table-cell") => {
            *cell = cell.saturating_sub(1);
            let t = out.trim_end_matches(' ').len();
            out.truncate(t);
            out.push_str(" | ");
        }
        (Format::Docx, "w:tr") | (Format::Odt, "table:table-row") => {
            let t = out.trim_end_matches([' ', '|']).len();
            out.truncate(t);
            out.push('\n');
        }
        _ => {}
    }
}

/// Lines trimmed on the right, no more than one empty line in a row, nothing at the ends, and at most `cap` characters.
fn tidy(text: &str, cap: usize) -> (String, bool) {
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        blank = if line.is_empty() { blank + 1 } else { 0 };
        if blank > 1 {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    let out = out.trim();
    (out.chars().take(cap).collect(), out.chars().count() > cap)
}
