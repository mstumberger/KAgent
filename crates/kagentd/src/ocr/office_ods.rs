//! An ods spreadsheet as text (office-documents.md section 3.4): `content.xml` in two passes, the sheet list first, then the asked sheets'
//! rows through the grid. A repeat count (`table:number-rows-repeated`, `table:number-columns-repeated`, unbounded by the schema) is never
//! allocated or looped over for empty cells: it only moves the position. `table:formula` is never read.

use super::office::xml_part;
use super::office_grid::{col_name, one_line, Grid};
use super::office_pkg::{safe_label, Limits, Notes};
use super::office_xlsx::asked_sections;
use super::office_xlsx_parts::cell_cap;
use super::office_ods_cell::{cell_end, cell_start, value_of, Cell, Note};
use super::office_zip::{Budget, Zip};
use super::pdf::ranges;
use super::xml_scan::{Attrs, Event, Scanner, Text, MAX_DEPTH};

const CONTENT: &str = "content.xml";

/// A repeat count: a number, at least 1, at most `u32::MAX`; anything that is not a number is 1.
pub fn repeat(attrs: &Attrs, name: &str) -> u64 {
    let Some(v) = attrs.get(name) else { return 1 };
    let v = v.trim();
    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
        return 1;
    }
    v.parse::<u64>().unwrap_or(u64::MAX).clamp(1, u64::from(u32::MAX))
}

/// `table:display`: absent or `true` shows the table; `false`, and any value not known (failing closed), hides it.
fn shown_not(v: Option<&str>) -> bool {
    !matches!(v, None | Some("true"))
}

/// `table:visibility` of a row or a column: absent or `visible` shows it; `collapse`, `filter` and any value not known (failing closed) hide it.
fn collapsed(v: Option<&str>) -> bool {
    !matches!(v, None | Some("visible"))
}

struct SheetRef {
    name: String,
    hidden: bool,
}

/// Pass 1: the top-level tables in document order (at most `limits.rels`), hidden by `table:display="false"` on the table or on its automatic
/// style's table properties (neither confirmed in documentation).
fn sheets(xml: &str, limits: &Limits, notes: &mut Notes) -> Result<Vec<SheetRef>, String> {
    let (mut hidden_styles, mut style): (Vec<String>, Option<String>) = (Vec::new(), None);
    let (mut out, mut depth, mut over) = (Vec::new(), 0usize, false);
    for event in Scanner::new(xml, MAX_DEPTH) {
        match event.map_err(|e| format!("{CONTENT}: {e}"))? {
            Event::Start { name: "style:style", attrs, empty } => {
                style = (!empty && attrs.get("style:family").as_deref() == Some("table")).then(|| attrs.get("style:name").unwrap_or_default());
            }
            Event::Start { name: "style:table-properties", attrs, .. } => {
                if let Some(s) = style.as_ref().filter(|_| shown_not(attrs.get("table:display").as_deref())) {
                    hidden_styles.push(s.clone());
                }
            }
            Event::End { name: "style:style" } => style = None,
            Event::Start { name: "table:table", attrs, empty } => {
                if depth == 0 {
                    if out.len() >= limits.rels {
                        over = true;
                    } else {
                        let by_style = attrs.get("table:style-name").is_some_and(|s| hidden_styles.contains(&s));
                        out.push(SheetRef { name: safe_label(&attrs.get("table:name").unwrap_or_default()), hidden: by_style || shown_not(attrs.get("table:display").as_deref()) });
                    }
                }
                depth += usize::from(!empty);
            }
            Event::End { name: "table:table" } => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    if over {
        notes.left_out.push(format!("sheets past {} are not listed", limits.rels));
    }
    Ok(out)
}

/// One stretch of a row: empty columns, or a non-empty cell repeated `n` times.
enum Run {
    Gap(u64),
    Cell { n: u64, text: String, cut: bool },
}

/// Pass 2 for one sheet: its rows and comments.
struct SheetReader<'l> {
    limits: &'l Limits,
    /// Elements open inside the sheet's `table:table`, and how many of them are being skipped.
    depth: usize,
    skip: usize,
    /// The number of the row being read (the next one between rows).
    row_pos: u64,
    /// The row being read: its repeat count, hidden, and its non-empty cells (with their repeats).
    row: Option<(u64, bool, u64)>,
    col: u64,
    runs: Vec<Run>,
    /// Non-empty cells of the row past the last column.
    past: u64,
    /// The next column a `table:table-column` describes.
    col_pos: u64,
    cell: Option<Cell>,
    comments: Vec<String>,
    comments_over: u64,
}

impl<'l> SheetReader<'l> {
    fn new(limits: &'l Limits) -> Self {
        Self { limits, depth: 0, skip: 0, row_pos: 1, row: None, col: 1, runs: Vec::new(), past: 0, col_pos: 1, cell: None, comments: Vec::new(), comments_over: 0 }
    }

    fn start(&mut self, grid: &mut Grid, name: &str, attrs: &Attrs, empty: bool) {
        if self.skip > 0 {
            self.skip += usize::from(!empty);
            return;
        }
        if let Some(cell) = self.cell.as_mut() {
            cell_start(cell, name, attrs, empty);
            return;
        }
        match name {
            "table:table-row" => {
                self.end_row(grid);
                // `table:visibility` is not confirmed in documentation.
                let hidden = collapsed(attrs.get("table:visibility").as_deref());
                self.row = Some((repeat(attrs, "table:number-rows-repeated"), hidden, 0));
                self.col = 1;
                if empty {
                    self.end_row(grid);
                }
            }
            // A column's style comes before the rows: a hidden one labels its cells (`table:visibility` not confirmed in documentation).
            "table:table-column" if self.row.is_none() => {
                let n = repeat(attrs, "table:number-columns-repeated");
                if collapsed(attrs.get("table:visibility").as_deref()) {
                    grid.hide_columns(self.col_pos, self.col_pos.saturating_add(n - 1));
                }
                self.col_pos = self.col_pos.saturating_add(n);
            }
            "table:table-cell" | "table:covered-table-cell" if self.row.is_some() => {
                self.cell = Some(Cell { n: repeat(attrs, "table:number-columns-repeated"), covered: name == "table:covered-table-cell", value: value_of(attrs), ..Cell::default() });
                if empty {
                    self.end_cell();
                }
            }
            // Drawings, forms and any table outside a cell are not rows of the sheet.
            "table:table" | "table:shapes" | "office:forms" | "office:annotation" | "table:named-expressions" if !empty => self.skip = 1,
            _ => {}
        }
    }

    fn end(&mut self, grid: &mut Grid, name: &str) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        if let Some(cell) = self.cell.as_mut() {
            if cell_end(cell, name) {
                self.end_cell();
            }
            return;
        }
        if name == "table:table-row" {
            self.end_row(grid);
        }
    }

    fn text(&mut self, t: &Text) {
        let cap = cell_cap(self.limits);
        let Some(cell) = self.cell.as_mut() else { return };
        if cell.skip > 0 {
            return;
        }
        if let Some(note) = cell.note.as_mut() {
            if note.in_author {
                t.push_capped(&mut note.author, 400);
            } else if note.in_p > 0 {
                t.push_capped(&mut note.text, cap);
            }
        } else if cell.in_p > 0 && t.push_capped(&mut cell.text, cap) {
            cell.cut = true;
        }
    }

    /// A cell ends: a run of the row, its comment, and the column moves on by its repeat count.
    fn end_cell(&mut self) {
        let Some(mut cell) = self.cell.take() else { return };
        if let Some(note) = cell.done.take() {
            self.comment(note);
        }
        let text = if cell.text.trim().is_empty() && !cell.cut { cell.value.take().unwrap_or_default() } else { std::mem::take(&mut cell.text) };
        // Empty by what the grid would print: a cell of only control characters must not make a row worth repeating.
        let empty = cell.covered || (one_line(&text, 1).0.is_empty() && !cell.cut);
        if empty {
            if let Some(Run::Gap(g)) = self.runs.last_mut() {
                *g = g.saturating_add(cell.n);
            } else {
                self.runs.push(Run::Gap(cell.n));
            }
        } else if self.col > self.limits.max_cols {
            self.past = self.past.saturating_add(cell.n);
        } else {
            if let Some((_, _, cells)) = self.row.as_mut() {
                *cells = cells.saturating_add(cell.n);
            }
            self.runs.push(Run::Cell { n: cell.n, text, cut: cell.cut });
        }
        self.col = self.col.saturating_add(cell.n);
    }

    fn comment(&mut self, note: Note) {
        if self.comments.len() >= self.limits.comments {
            self.comments_over += 1;
            return;
        }
        let at = format!("{}{}", col_name(self.col), self.row_pos);
        let author = safe_label(note.author.trim());
        let who = if author.is_empty() { String::new() } else { format!(" ({author})") };
        self.comments.push(format!("- {}{who}: {}", safe_label(&at), one_line(&note.text, self.limits.cell_chars).0));
    }

    /// A row ends: printed as many times as it repeats and the edges and caps allow (the grid stops it at its caps); past the last row it is
    /// counted by multiplication, never by a loop. An empty row only moves the position.
    fn end_row(&mut self, grid: &mut Grid) {
        let Some((n, hidden, cells)) = self.row.take() else { return };
        let runs = std::mem::take(&mut self.runs);
        let (past, at) = (std::mem::take(&mut self.past), self.row_pos);
        self.row_pos = self.row_pos.saturating_add(n);
        grid.count_past_edge(past.saturating_mul(n));
        // A speed shortcut, not a bound: a row with no kept cell would only move the position each time (its gaps are one run), and `row_pos`
        // only grows, so without it the loop below still runs at most 1,048,576 times per sheet. With it, an empty repeated row costs nothing.
        if cells == 0 {
            return;
        }
        let rows_left = self.limits.max_rows.saturating_add(1).saturating_sub(at);
        let print = n.min(rows_left);
        grid.count_past_edge((n - print).saturating_mul(cells));
        for i in 0..print {
            if grid.stopped() {
                return;
            }
            grid.row(at + i, hidden);
            let mut col = 1u64;
            for run in &runs {
                match run {
                    Run::Gap(g) => col = col.saturating_add(*g),
                    Run::Cell { n: 1, text, cut } => {
                        grid.cell(col, text, *cut);
                        col = col.saturating_add(1);
                    }
                    Run::Cell { n, text, .. } => {
                        grid.repeated(col, *n, text);
                        col = col.saturating_add(*n);
                    }
                }
            }
            grid.end_row();
        }
    }

    /// The sheet ends: its last row, then its comments. True when the answer is full.
    fn finish(mut self, grid: &mut Grid, notes: &mut Notes) -> bool {
        self.end_row(grid);
        if grid.stopped() {
            return true;
        }
        grid.end_section();
        if !self.comments.is_empty() {
            grid.line("Comments:");
            for c in &self.comments {
                grid.line(c);
            }
        }
        if self.comments_over > 0 {
            notes.left_out.push(format!("{} comments past {} in one sheet: not read", self.comments_over, self.limits.comments));
        }
        grid.stopped()
    }
}

/// The text of the spreadsheet in `zip` and its header's words (`spreadsheet, 3 sheets (1 hidden)`). `pages`: the sheets to read, by number.
pub fn read(zip: &Zip, limits: &Limits, pages: Option<&[u32]>, budget: &mut Budget, notes: &mut Notes) -> Result<(String, String), String> {
    let Some(xml) = xml_part(zip, CONTENT, budget)? else { return Ok(("spreadsheet, 0 sheets".into(), String::new())) };
    let list = sheets(&xml, limits, notes)?;
    let total = list.len();
    let hidden = list.iter().filter(|s| s.hidden).count();
    let what = format!("spreadsheet, {total} sheet{}{}", if total == 1 { "" } else { "s" }, if hidden > 0 { format!(" ({hidden} hidden)") } else { String::new() });
    let asked = asked_sections(pages, total, "spreadsheet", "sheets", limits.sheets_per_call, notes);
    let mut grid = Grid::new(limits);
    let (mut index, mut skip, mut cut_at) = (0usize, 0usize, None);
    let mut reader: Option<SheetReader> = None;
    for event in Scanner::new(&xml, MAX_DEPTH) {
        let event = event.map_err(|e| format!("{CONTENT}: {e}"))?;
        if let Some(r) = reader.as_mut() {
            match &event {
                Event::Start { name, attrs, empty } => {
                    r.depth += usize::from(!empty);
                    r.start(&mut grid, name, attrs, *empty);
                }
                Event::End { name } if r.depth > 0 => {
                    r.depth -= 1;
                    r.end(&mut grid, name);
                }
                Event::End { .. } => {
                    if let Some(done) = reader.take() {
                        if done.finish(&mut grid, notes) {
                            cut_at = asked.iter().position(|n| *n as usize == index);
                            break;
                        }
                    }
                }
                Event::Text(t) => r.text(t),
            }
            continue;
        }
        match event {
            Event::Start { empty: false, .. } if skip > 0 => skip += 1,
            Event::End { .. } if skip > 0 => skip -= 1,
            Event::Start { name: "table:table", empty, .. } => {
                index += 1;
                let wanted = index <= total && asked.binary_search(&u32::try_from(index).unwrap_or(u32::MAX)).is_ok();
                if empty {
                    continue;
                }
                if !wanted {
                    skip = 1;
                    continue;
                }
                let s = &list[index - 1];
                let label = if s.hidden { " (hidden)" } else { "" };
                grid.section(&format!("## Sheet {index} of {total}: \"{}\"{label}", s.name), format!("sheet {index} \"{}\"", s.name));
                reader = Some(SheetReader::new(limits));
            }
            _ => {}
        }
    }
    // A part cut off inside a sheet: what was read of it is kept.
    if let Some(done) = reader.take() {
        if done.finish(&mut grid, notes) && cut_at.is_none() {
            cut_at = asked.iter().position(|n| *n as usize == index);
        }
    }
    let next = cut_at.and_then(|pos| (pos + 1 < asked.len()).then(|| ranges(&asked[pos + 1..])));
    Ok((what, grid.finish(notes, next.as_deref())))
}
