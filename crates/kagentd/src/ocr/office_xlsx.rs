//! An xlsx workbook as text (office-documents.md section 3.2): the workbook's sheet list in its own order, the relationships to the parts,
//! the shared strings, the styles when a number needs them, each asked sheet's cells through the grid, and its comments. Formulas are never
//! read: only the value the file stored. External targets are never resolved; macro and embedded parts are never inflated.

use std::borrow::Cow;

use super::office::xml_part;
use super::office_grid::{hidden_flag, Grid};
use super::office_pkg::{rels, rels_part_of, safe_label, target, Limits, Notes, Rel, Target};
use super::office_xlsx_fmt::{as_date, styles, NumKind};
use super::office_xlsx_parts::{cell_cap, comments, layout, shared_strings, RichText, SharedStrings};
use super::office_zip::{Budget, Zip};
use super::pdf::ranges;
use super::xml_scan::{local_name, Event, Scanner, MAX_DEPTH};

const WORKBOOK: &str = "xl/workbook.xml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Visible,
    Hidden,
    VeryHidden,
    /// A `state` the reader does not know: counted and labelled as hidden, never as visible.
    Unknown,
}

impl Shown {
    pub fn label(self) -> &'static str {
        match self {
            Shown::Visible => "",
            Shown::Hidden => " (hidden)",
            Shown::VeryHidden => " (very hidden)",
            Shown::Unknown => " (hidden?)",
        }
    }
}

struct SheetRef {
    name: String,
    rel: Option<String>,
    shown: Shown,
}

/// The sheets of `xl/workbook.xml` in document order (at most `limits.rels`), and whether it counts dates from 1904.
fn workbook(xml: &str, limits: &Limits, notes: &mut Notes) -> Result<(Vec<SheetRef>, bool), String> {
    let (mut sheets, mut date1904, mut over) = (Vec::new(), false, false);
    for event in Scanner::new(xml, MAX_DEPTH) {
        let Event::Start { name, attrs, .. } = event.map_err(|e| format!("{WORKBOOK}: {e}"))? else { continue };
        match local_name(name) {
            // The values `1`/`true` and the default (1900) are not confirmed in documentation.
            "workbookPr" => date1904 = attrs.get("date1904").is_some_and(|v| v == "1" || v == "true"),
            "sheet" if sheets.len() >= limits.rels => over = true,
            "sheet" => {
                // `visible`, `hidden` and `veryHidden` are from the schema as remembered, not confirmed in documentation: any other value fails
                // closed (labelled `(hidden?)`).
                let shown = match attrs.get("state").as_deref() {
                    None | Some("visible") => Shown::Visible,
                    Some("hidden") => Shown::Hidden,
                    Some("veryHidden") => Shown::VeryHidden,
                    Some(_) => Shown::Unknown,
                };
                sheets.push(SheetRef { name: safe_label(&attrs.get("name").unwrap_or_default()), rel: attrs.rel_id(), shown });
            }
            _ => {}
        }
    }
    if over {
        notes.left_out.push(format!("sheets past {} are not listed", limits.rels));
    }
    Ok((sheets, date1904))
}

/// What one workbook read needs while its sheets are read.
struct Book<'a> {
    zip: &'a Zip<'a>,
    limits: &'a Limits,
    budget: &'a mut Budget,
    notes: &'a mut Notes,
    rels: Vec<Rel>,
    sst: SharedStrings,
    date1904: bool,
    styles: Option<Vec<NumKind>>,
    past_strings: u64,
}

impl Book<'_> {
    /// The rels of `part`, if it has any.
    fn rels_of(&mut self, part: &str) -> Result<Vec<Rel>, String> {
        let name = rels_part_of(part);
        if !self.zip.has(&name) {
            return Ok(Vec::new());
        }
        match xml_part(self.zip, &name, self.budget)? {
            Some(xml) => rels(&xml, &name, self.limits, self.notes),
            None => Ok(Vec::new()),
        }
    }

    /// The part a workbook relationship whose type ends with `suffix` leads to, else `fallback` when it is in the zip.
    fn part_by_type(&self, suffix: &str, fallback: &str) -> Option<String> {
        let by_rel = self.rels.iter().find(|r| r.kind.ends_with(suffix)).map(|r| target(self.zip, WORKBOOK, r));
        match by_rel {
            Some(Target::Part(p)) => Some(p),
            Some(_) => None,
            None => self.zip.find(fallback).map(str::to_string),
        }
    }

    /// The kind of style `s`, the styles read the first time one is needed.
    fn style(&mut self, s: usize) -> Result<NumKind, String> {
        if self.styles.is_none() {
            let loaded = match self.part_by_type("/styles", "xl/styles.xml") {
                Some(part) => match xml_part(self.zip, &part, self.budget)? {
                    Some(xml) => styles(&xml, self.limits, self.notes)?,
                    None => Vec::new(),
                },
                None => Vec::new(),
            };
            self.styles = Some(loaded);
        }
        Ok(self.styles.as_ref().and_then(|k| k.get(s).copied()).unwrap_or(NumKind::Number))
    }

    /// The printed value of a cell by its type `t` (the default, a number, is not confirmed in documentation).
    /// A shared string is lent, never copied: a cell the grid then refuses costs nothing.
    fn value<'v>(&'v mut self, t: &str, style: Option<usize>, v: &str) -> Result<Cow<'v, str>, String> {
        if t == "s" {
            return Ok(match v.trim().parse::<usize>().ok() {
                Some(i) if i < self.sst.strings.len() => Cow::Borrowed(self.sst.strings[i].as_str()),
                _ => {
                    self.past_strings += 1;
                    Cow::Borrowed("")
                }
            });
        }
        Ok(Cow::Owned(match t {
            "b" => match v.trim() {
                "1" => "TRUE".into(),
                "0" => "FALSE".into(),
                other => other.into(),
            },
            "n" | "" => match style {
                Some(s) => match self.style(s)? {
                    NumKind::Number => v.into(),
                    kind => as_date(v, kind, self.date1904).unwrap_or_else(|| v.into()),
                },
                None => v.into(),
            },
            _ => v.into(),
        }))
    }
}

/// A run of ASCII digits as a number, saturating (a hostile `99999999999999999999` is past every edge, never an overflow).
pub fn digits(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(s.bytes().fold(0u64, |n, b| n.saturating_mul(10).saturating_add(u64::from(b - b'0'))))
}

/// The column of an A1 address (`XFD7` -> 16384), saturating; `None` when it does not start with letters.
pub fn column_of(address: &str) -> Option<u64> {
    let letters = address.bytes().take_while(u8::is_ascii_alphabetic);
    let col = letters.fold(0u64, |n, b| n.saturating_mul(26).saturating_add(u64::from(b.to_ascii_uppercase() - b'A' + 1)));
    (col > 0).then_some(col)
}

/// One sheet's cells into the grid.
fn sheet(xml: &str, part: &str, book: &mut Book, grid: &mut Grid) -> Result<(), String> {
    let cap = cell_cap(book.limits);
    let lay = layout(xml, part, book.limits)?;
    for &(a, b) in &lay.hidden_cols {
        grid.hide_columns(a, b);
    }
    for &m in &lay.merges {
        grid.merge(m);
    }
    let (mut row, mut col, mut skip) = (0u64, 0u64, 0usize);
    // The cell being read: its type, style, and the value collected from `v` or `is`.
    let mut cell: Option<(String, Option<usize>, RichText)> = None;
    let mut in_v = false;
    for event in Scanner::new(xml, MAX_DEPTH) {
        if grid.stopped() {
            break;
        }
        let event = event.map_err(|e| format!("{part}: {e}"))?;
        if skip > 0 {
            match event {
                Event::Start { empty: false, .. } => skip += 1,
                Event::End { .. } => skip -= 1,
                _ => {}
            }
            continue;
        }
        match &event {
            Event::Start { name, attrs, empty } => match local_name(name) {
                "row" if cell.is_none() => {
                    row = attrs.get("r").and_then(|r| digits(&r)).unwrap_or(row.saturating_add(1));
                    col = 0;
                    // `hidden`, `ht` and the sheet's `zeroHeight` are not confirmed in documentation. An unknown `hidden` value, a row of height
                    // 0, and a row of a zero-height sheet that gives no height of its own are labelled hidden.
                    let ht = attrs.get("ht").and_then(|h| h.trim().parse::<f64>().ok());
                    let hidden = hidden_flag(attrs.get("hidden").as_deref()) || ht == Some(0.0) || (lay.zero_height && !ht.is_some_and(|h| h > 0.0));
                    grid.row(row, hidden);
                    if *empty {
                        grid.end_row();
                    }
                }
                "c" if cell.is_none() => {
                    col = attrs.get("r").and_then(|r| column_of(&r)).unwrap_or(col.saturating_add(1));
                    if !*empty {
                        let t = attrs.get("t").unwrap_or_default();
                        cell = Some((t, attrs.get("s").and_then(|s| s.parse().ok()), RichText::default()));
                    }
                }
                // The formula is never read: the whole element is skipped.
                "f" if !*empty => skip = 1,
                "v" if cell.is_some() && !*empty => in_v = true,
                _ => {
                    if let Some((_, _, r)) = cell.as_mut() {
                        r.feed(&event, cap);
                    }
                }
            },
            Event::End { name } => match local_name(name) {
                "v" => in_v = false,
                "row" if cell.is_none() => grid.end_row(),
                "c" => {
                    if let Some((t, style, r)) = cell.take() {
                        // A `;;;` format shows the owner nothing: the cell is read and labelled.
                        let label = match style {
                            Some(s) if book.style(s)? == NumKind::Hidden => "(hidden by its number format) ",
                            _ => "",
                        };
                        let shown = if t == "inlineStr" { Cow::Owned(r.text) } else { book.value(&t, style, &r.text)? };
                        grid.cell_with(col, &shown, r.cut, label);
                    }
                }
                _ => {
                    if let Some((_, _, r)) = cell.as_mut() {
                        r.feed(&event, cap);
                    }
                }
            },
            Event::Text(t) => {
                if let Some((_, _, r)) = cell.as_mut() {
                    if in_v {
                        if t.push_capped(&mut r.text, cap) {
                            r.cut = true;
                        }
                    } else {
                        r.feed(&event, cap);
                    }
                }
            }
        }
    }
    grid.end_row();
    Ok(())
}

/// The text of the workbook in `zip` and its header's words (`workbook, 3 sheets (1 hidden)`). `pages`: the sheets to read, by number.
pub fn read(zip: &Zip, limits: &Limits, pages: Option<&[u32]>, budget: &mut Budget, notes: &mut Notes) -> Result<(String, String), String> {
    let Some(xml) = xml_part(zip, WORKBOOK, budget)? else { return Ok(("workbook, 0 sheets".into(), String::new())) };
    let (sheets, date1904) = workbook(&xml, limits, notes)?;
    let mut book = Book { zip, limits, budget, notes, rels: Vec::new(), sst: SharedStrings { strings: Vec::new(), dropped: 0 }, date1904, styles: None, past_strings: 0 };
    book.rels = book.rels_of(WORKBOOK)?;
    if let Some(part) = book.part_by_type("/sharedStrings", "xl/sharedStrings.xml") {
        if let Some(xml) = xml_part(zip, &part, book.budget)? {
            book.sst = shared_strings(&xml, &part, limits)?;
        }
    }
    let total = sheets.len();
    let hidden = sheets.iter().filter(|s| s.shown != Shown::Visible).count();
    let what = format!("workbook, {total} sheet{}{}", if total == 1 { "" } else { "s" }, if hidden > 0 { format!(" ({hidden} hidden)") } else { String::new() });
    let asked = asked_sections(pages, total, "workbook", "sheets", limits.sheets_per_call, book.notes);
    let mut grid = Grid::new(limits);
    let mut cut_at = None;
    for (pos, &n) in asked.iter().enumerate() {
        let s = &sheets[n as usize - 1];
        grid.section(&format!("## Sheet {n} of {total}: \"{}\"{}", s.name, s.shown.label()), format!("sheet {n} \"{}\"", s.name));
        read_sheet(&mut book, &mut grid, s)?;
        if grid.stopped() {
            cut_at = Some(pos);
            break;
        }
    }
    if book.sst.dropped > 0 {
        book.notes.left_out.push(format!("{} shared strings past {} strings or {} MB: not kept", book.sst.dropped, limits.shared_strings, limits.shared_bytes / (1024 * 1024)));
    }
    if book.past_strings > 0 {
        book.notes.left_out.push(format!("{} cells name a shared string that is not kept: printed empty", book.past_strings));
    }
    let next = cut_at.and_then(|pos| (pos + 1 < asked.len()).then(|| ranges(&asked[pos + 1..])));
    let text = grid.finish(book.notes, next.as_deref());
    Ok((what, text))
}

/// One sheet's heading is written; its cells, or why they are not read, and its comments.
fn read_sheet(book: &mut Book, grid: &mut Grid, s: &SheetRef) -> Result<(), String> {
    let rel = s.rel.as_ref().and_then(|id| book.rels.iter().find(|r| &r.id == id)).cloned();
    let Some(rel) = rel else {
        grid.line("(not found in the file)");
        return Ok(());
    };
    // The type text is not confirmed in documentation: the suffix covers the transitional and the strict one.
    if !rel.kind.ends_with("/worksheet") {
        grid.line("(not a worksheet: not read)");
        return Ok(());
    }
    let part = match target(book.zip, WORKBOOK, &rel) {
        Target::Part(p) => p,
        Target::NotReadable => {
            grid.line("(not read: not a sheet)");
            return Ok(());
        }
        Target::External | Target::Missing => {
            grid.line("(not found in the file)");
            return Ok(());
        }
    };
    let Some(xml) = xml_part(book.zip, &part, book.budget)? else {
        grid.line("(not read: the document's size limit)");
        return Ok(());
    };
    sheet(&xml, &part, book, grid)?;
    if grid.stopped() {
        return Ok(());
    }
    grid.end_section();
    let sheet_rels = book.rels_of(&part)?;
    if let Some(Target::Part(c)) = sheet_rels.iter().find(|r| r.kind.ends_with("/comments")).map(|r| target(book.zip, &part, r)) {
        if let Some(xml) = xml_part(book.zip, &c, book.budget)? {
            let lines = comments(&xml, &c, book.limits, book.notes)?;
            if !lines.is_empty() {
                grid.line("Comments:");
                for l in lines {
                    grid.line(&l);
                }
            }
        }
    }
    Ok(())
}

/// The section numbers to read: `pages` or all, those past the end said in a note, at most `per_call` (the rest named in a note).
pub fn asked_sections(pages: Option<&[u32]>, total: usize, whole: &str, unit: &str, per_call: usize, notes: &mut Notes) -> Vec<u32> {
    let all: Vec<u32> = match pages {
        Some(p) => p.to_vec(),
        None => (1..=u32::try_from(total).unwrap_or(u32::MAX)).collect(),
    };
    let (mut asked, past): (Vec<u32>, Vec<u32>) = all.into_iter().partition(|n| *n >= 1 && (*n as usize) <= total);
    if !past.is_empty() {
        let verb = if past.len() == 1 { "does" } else { "do" };
        let counted = if total == 1 { unit.trim_end_matches('s') } else { unit };
        notes.left_out.push(format!("the {whole} has {total} {counted}; {} {verb} not exist", ranges(&past)));
    }
    if asked.len() > per_call {
        let rest = asked.split_off(per_call);
        notes.left_out.push(format!("{unit} {} not read: ask for pages: {}", ranges(&rest), ranges(&rest)));
    }
    asked
}
