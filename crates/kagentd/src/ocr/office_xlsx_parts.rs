//! The shared strings and the comments of an xlsx (office-documents.md section 3.2): kept under their caps, never allocated from a count the
//! file states. The element names of the comments part are from the schema as remembered, not confirmed in documentation.

use super::office_grid::{hidden_flag, one_line, MAX_MERGES};
use super::office_pkg::{safe_label, Limits, Notes};
use super::office_xlsx::{column_of, digits};
use super::xml_scan::{local_name, Event, Scanner, MAX_DEPTH};

/// Collects the text of `t` elements of a rich text (`si`, `is`, a comment's `text`), leaving out phonetic guides (`rPh`, `phoneticPr`; not
/// confirmed in documentation that this is right) and stopping at `cap` bytes.
#[derive(Default)]
pub struct RichText {
    pub text: String,
    pub cut: bool,
    in_t: usize,
    skip: usize,
}

impl RichText {
    /// Feeds one event of the rich text's content; `cap` bounds the bytes kept.
    pub fn feed(&mut self, event: &Event, cap: usize) {
        match event {
            Event::Start { empty: true, .. } => {}
            Event::Start { name, .. } => {
                if self.skip > 0 || matches!(local_name(name), "rPh" | "phoneticPr") {
                    self.skip += 1;
                } else if local_name(name) == "t" {
                    self.in_t += 1;
                }
            }
            Event::End { name } => {
                if self.skip > 0 {
                    self.skip -= 1;
                } else if local_name(name) == "t" {
                    self.in_t = self.in_t.saturating_sub(1);
                }
            }
            Event::Text(t) => {
                if self.skip == 0 && self.in_t > 0 && t.push_capped(&mut self.text, cap) {
                    self.cut = true;
                }
            }
        }
    }
}

/// The bytes a cell's text is collected to: past that it is cut (every character is at most 4 bytes).
pub fn cell_cap(limits: &Limits) -> usize {
    limits.cell_chars.saturating_mul(4).saturating_add(4)
}

/// The shared string table: at most `shared_strings` entries and `shared_bytes` bytes; what is past them is not kept.
pub struct SharedStrings {
    pub strings: Vec<String>,
    /// Strings in the file past what was kept.
    pub dropped: u64,
}

pub fn shared_strings(xml: &str, part: &str, limits: &Limits) -> Result<SharedStrings, String> {
    let (mut strings, mut dropped, mut bytes) = (Vec::new(), 0u64, 0usize);
    let mut si: Option<RichText> = None;
    let cap = cell_cap(limits);
    for event in Scanner::new(xml, MAX_DEPTH) {
        let event = event.map_err(|e| format!("{part}: {e}"))?;
        match (&event, si.as_mut()) {
            (Event::Start { name, empty, .. }, None) if local_name(name) == "si" => {
                if *empty {
                    push(&mut strings, &mut dropped, &mut bytes, String::new(), limits);
                } else {
                    si = Some(RichText::default());
                }
            }
            (Event::End { name }, Some(r)) if local_name(name) == "si" && r.skip == 0 => {
                let text = std::mem::take(&mut r.text);
                si = None;
                push(&mut strings, &mut dropped, &mut bytes, text, limits);
            }
            (_, Some(r)) => r.feed(&event, cap),
            _ => {}
        }
    }
    Ok(SharedStrings { strings, dropped })
}

fn push(strings: &mut Vec<String>, dropped: &mut u64, bytes: &mut usize, text: String, limits: &Limits) {
    if strings.len() >= limits.shared_strings || bytes.saturating_add(text.len()) > limits.shared_bytes {
        *dropped = dropped.saturating_add(1);
        return;
    }
    *bytes += text.len();
    strings.push(text);
}

struct Pending {
    cell: String,
    by: Option<usize>,
    text: RichText,
}

/// The comments of one sheet as lines `- B2 (Ana): text`, at most `comments`; authors at most `authors`.
pub fn comments(xml: &str, part: &str, limits: &Limits, notes: &mut Notes) -> Result<Vec<String>, String> {
    let (mut authors, mut lines): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    // The comment being read: its cell, its author's index and its text.
    let (mut author, mut comment): (Option<RichText>, Option<Pending>) = (None, None);
    let mut over = 0u64;
    let cap = cell_cap(limits);
    for event in Scanner::new(xml, MAX_DEPTH) {
        let event = event.map_err(|e| format!("{part}: {e}"))?;
        match &event {
            Event::Start { name, attrs, empty: false } if comment.is_none() && author.is_none() => match local_name(name) {
                "author" => author = Some(RichText { in_t: 1, ..RichText::default() }),
                "comment" => comment = Some(Pending { cell: attrs.get("ref").unwrap_or_default(), by: attrs.get("authorId").and_then(|a| a.parse().ok()), text: RichText::default() }),
                _ => {}
            },
            Event::End { name } if local_name(name) == "author" && author.is_some() => {
                let a = author.take().map(|r| r.text).unwrap_or_default();
                if authors.len() < limits.authors {
                    authors.push(a);
                }
            }
            Event::End { name } if local_name(name) == "comment" && comment.is_some() => {
                let Some(Pending { cell, by, text }) = comment.take() else { continue };
                if lines.len() >= limits.comments {
                    over += 1;
                    continue;
                }
                let (text, _) = one_line(&text.text, limits.cell_chars);
                let who = by.and_then(|i| authors.get(i)).map(|a| format!(" ({})", safe_label(a))).filter(|a| a != " ()").unwrap_or_default();
                lines.push(format!("- {}{who}: {text}", safe_label(&cell)));
            }
            _ => {
                if let Some(a) = author.as_mut() {
                    a.feed(&event, 400);
                } else if let Some(c) = comment.as_mut() {
                    c.text.feed(&event, cap);
                }
            }
        }
    }
    if over > 0 {
        notes.left_out.push(format!("{over} comments past {} in one sheet: not read", limits.comments));
    }
    Ok(lines)
}

/// What a worksheet says about how it is shown, read before its cells (`cols` come before `sheetData`, `mergeCells` after it): hidden columns,
/// merged areas and whether rows are zero height unless they say otherwise. The names `col min max hidden`, `mergeCell ref` and
/// `sheetFormatPr zeroHeight` are from the schema as remembered, not confirmed in documentation.
#[derive(Default)]
pub struct Layout {
    pub hidden_cols: Vec<(u64, u64)>,
    pub merges: Vec<(u64, u64, u64, u64)>,
    pub zero_height: bool,
}

pub fn layout(xml: &str, part: &str, limits: &Limits) -> Result<Layout, String> {
    let mut lay = Layout::default();
    for event in Scanner::new(xml, MAX_DEPTH) {
        let Event::Start { name, attrs, .. } = event.map_err(|e| format!("{part}: {e}"))? else { continue };
        match local_name(name) {
            "col" if hidden_flag(attrs.get("hidden").as_deref()) && lay.hidden_cols.len() <= limits.rels => {
                if let (Some(a), Some(b)) = (attrs.get("min").and_then(|v| digits(&v)), attrs.get("max").and_then(|v| digits(&v))) {
                    lay.hidden_cols.push((a, b));
                }
            }
            "mergeCell" if lay.merges.len() <= MAX_MERGES => {
                if let Some(area) = attrs.get("ref").and_then(|r| area(&r)) {
                    lay.merges.push(area);
                }
            }
            "sheetFormatPr" => lay.zero_height = attrs.get("zeroHeight").is_some_and(|v| hidden_flag(Some(&v))),
            _ => {}
        }
    }
    Ok(lay)
}

/// `B2:D4` as (first row, first column, last row, last column).
fn area(r: &str) -> Option<(u64, u64, u64, u64)> {
    let (a, b) = r.split_once(':')?;
    let cell = |s: &str| -> Option<(u64, u64)> {
        let col = column_of(s)?;
        let row = digits(s.trim_start_matches(|c: char| c.is_ascii_alphabetic()))?;
        Some((row, col))
    };
    let ((r1, c1), (r2, c2)) = (cell(a)?, cell(b)?);
    Some((r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)))
}
