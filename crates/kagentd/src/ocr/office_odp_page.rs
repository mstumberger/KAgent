//! One page of an odp (office-documents.md section 3.6): the text of its frames and tables, its notes, its annotations. A repeat count of a
//! table (`table:number-rows-repeated`, `table:number-columns-repeated`, unbounded by the schema) is never looped over beyond the caps of the
//! answer: an empty cell or row only moves on, a non-empty one is written at most as often as the row and the answer have room for.
//! The attribute `presentation:class` values below are from the schema as remembered, not confirmed in documentation.

use super::office_grid::one_line;
use super::office_lines::Page;
use super::office_ods::repeat;
use super::office_pkg::{safe_label, Limits};
use super::office_xlsx_parts::cell_cap;
use super::office_xml::spaces;
use super::xml_scan::{Attrs, Text};

/// An annotation being read.
#[derive(Default)]
struct Annotation {
    author: String,
    in_author: bool,
    text: String,
}

pub struct PageReader<'l> {
    limits: &'l Limits,
    /// Elements open inside the page's `draw:page` (kept by the caller), and how many of them are being skipped.
    pub depth: usize,
    skip: usize,
    pub page: Page,
    in_notes: bool,
    in_p: usize,
    cur: String,
    cut: bool,
    annotation: Option<Annotation>,
    /// Tables open (a nested one is flattened into its cell), the row and the cell being read: repeat count and what they hold.
    tables: usize,
    /// The row also counts the characters its fields take, so it never holds more than the answer could show.
    row: Option<(u64, Vec<String>, usize)>,
    cell: Option<(u64, String)>,
    /// Annotations past the limit, and cells of a row that did not fit.
    pub comments_over: u64,
    pub cells_over: u64,
}

impl<'l> PageReader<'l> {
    pub fn new(limits: &'l Limits) -> Self {
        Self { limits, depth: 0, skip: 0, page: Page::new(limits.output_chars, limits.cell_chars), in_notes: false, in_p: 0, cur: String::new(), cut: false, annotation: None, tables: 0, row: None, cell: None, comments_over: 0, cells_over: 0 }
    }

    pub fn start(&mut self, name: &str, attrs: &Attrs, empty: bool) {
        if self.skip > 0 {
            self.skip += usize::from(!empty);
            return;
        }
        match name {
            // Alt text, forms, tracked deletions, footnote numbers, the date of an annotation, covered cells and the frames of the page number,
            // the date and the footer are not read.
            "svg:title" | "svg:desc" | "office:forms" | "text:tracked-changes" | "text:note-citation" | "dc:date" | "table:covered-table-cell" if !empty => self.skip = 1,
            "draw:frame" if !empty && matches!(attrs.get("presentation:class").as_deref(), Some("page-number" | "date-time" | "footer" | "header")) => self.skip = 1,
            "presentation:notes" if !empty => self.in_notes = true,
            "office:annotation" if !empty => self.annotation = Some(Annotation::default()),
            "dc:creator" if !empty => {
                if let Some(a) = self.annotation.as_mut() {
                    a.in_author = true;
                }
            }
            "text:p" | "text:h" if !empty => {
                if self.in_p > 0 {
                    self.cur.push(' ');
                } else {
                    self.cur.clear();
                    self.cut = false;
                }
                self.in_p += 1;
            }
            "text:s" if self.in_p > 0 => self.cur.push_str(&" ".repeat(spaces(attrs))),
            "text:tab" | "text:line-break" if self.in_p > 0 => self.cur.push(' '),
            "table:table" if !empty => self.tables += 1,
            "table:table-row" if self.tables == 1 && !empty => self.row = Some((repeat(attrs, "table:number-rows-repeated"), Vec::new(), 0)),
            "table:table-cell" if self.tables == 1 && self.row.is_some() => {
                self.cell = Some((repeat(attrs, "table:number-columns-repeated"), String::new()));
                if empty {
                    self.end_cell();
                }
            }
            _ => {}
        }
    }

    pub fn end(&mut self, name: &str) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        match name {
            "text:p" | "text:h" if self.in_p > 0 => {
                self.in_p -= 1;
                if self.in_p == 0 {
                    self.paragraph();
                }
            }
            "dc:creator" => {
                if let Some(a) = self.annotation.as_mut() {
                    a.in_author = false;
                }
            }
            "office:annotation" => self.annotated(),
            "presentation:notes" => self.in_notes = false,
            "table:table" => self.tables = self.tables.saturating_sub(1),
            "table:table-cell" if self.tables == 1 && self.cell.is_some() => self.end_cell(),
            "table:table-row" if self.tables == 1 => self.end_row(),
            _ => {}
        }
    }

    pub fn text(&mut self, t: &Text) {
        if self.skip > 0 {
            return;
        }
        match self.annotation.as_mut() {
            Some(a) if a.in_author => {
                t.push_capped(&mut a.author, 400);
            }
            _ if self.in_p > 0 => self.cut |= t.push_capped(&mut self.cur, cell_cap(self.limits)),
            _ => {}
        }
    }

    /// A paragraph ends: it goes to the annotation, the table cell, the notes or the slide's text, in that order.
    fn paragraph(&mut self) {
        let mut text = std::mem::take(&mut self.cur);
        if self.cut {
            text.push_str("[...]");
        }
        let join = |into: &mut String| {
            if !into.is_empty() {
                into.push(' ');
            }
            into.push_str(&text);
        };
        if let Some(a) = self.annotation.as_mut() {
            join(&mut a.text);
        } else if let Some((_, c)) = self.cell.as_mut() {
            join(c);
        } else if self.in_notes {
            self.page.notes.push(&text);
        } else {
            self.page.text.push(&text);
        }
    }

    fn annotated(&mut self) {
        let Some(a) = self.annotation.take() else { return };
        if self.page.comments.len() >= self.limits.comments {
            self.comments_over += 1;
            return;
        }
        let who = safe_label(a.author.trim());
        let who = if who.is_empty() { String::new() } else { format!("{who}: ") };
        self.page.comments.push(format!("- {who}{}", one_line(&a.text, self.limits.cell_chars).0));
    }

    /// A cell ends: an empty one only holds its place when it is a single one; a non-empty one is written as many times as the row and the
    /// answer have room for, never by a loop over its repeat count.
    fn end_cell(&mut self) {
        let (Some((n, text)), Some((_, fields, chars))) = (self.cell.take(), self.row.as_mut()) else { return };
        let limits = self.limits;
        // Empty by what would be printed (the ods rule): a cell of only control characters must not make a row worth repeating.
        let (text, _) = one_line(&text, limits.cell_chars);
        if text.is_empty() {
            if n == 1 && fields.len() < limits.row_cells {
                fields.push(String::new());
                *chars += 3;
            }
            return;
        }
        let each = text.chars().count() + 3;
        let by_row = limits.row_cells.saturating_sub(fields.len()) as u64;
        // The room left in the ROW: a row never holds more than the answer could show, whatever its cells repeat.
        // One copy may cross the end of the answer (it is cut there); once the row is full, nothing more is held.
        let room = limits.output_chars.saturating_sub(*chars);
        let by_answer = if room == 0 { 0 } else { (room / each) as u64 + 1 };
        let times = n.min(by_row).min(by_answer);
        self.cells_over = self.cells_over.saturating_add(n - times);
        *chars = chars.saturating_add(each.saturating_mul(times as usize));
        for _ in 0..times {
            fields.push(text.clone());
        }
    }

    /// A row ends: its line is written as many times as it repeats and the answer has room for.
    fn end_row(&mut self) {
        let Some((n, mut fields, _)) = self.row.take() else { return };
        while fields.last().is_some_and(String::is_empty) {
            fields.pop();
        }
        if fields.is_empty() {
            return;
        }
        // Cleaned once: an empty line is never repeated, and `push` stops the loop the first time it keeps nothing.
        let (line, _) = one_line(&fields.join(" | "), self.limits.output_chars);
        if line.is_empty() {
            return;
        }
        let sink = if self.in_notes { &mut self.page.notes } else { &mut self.page.text };
        for _ in 0..n.min(self.limits.output_chars as u64) {
            if !sink.push(&line) {
                break;
            }
        }
    }
}
