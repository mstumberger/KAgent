//! The row printer of both spreadsheets (office-documents.md sections 2.1 and 4): a row is a line of its non-empty cells, and every cap of a
//! document (rows, columns, cells in a row, cells in the document, characters in a cell, characters in the answer) is checked here before
//! anything is kept. What a cap leaves out is counted and said in a note, never dropped silently.

use super::office_pkg::{Limits, Notes};

/// The column letters of `col` (1 is A, 16384 is XFD).
pub fn col_name(col: u64) -> String {
    let (mut n, mut out) = (col, Vec::new());
    while n > 0 {
        let r = (n - 1) % 26;
        out.push(b'A' + r as u8);
        n = (n - 1) / 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// The text of a cell or a comment on one line: line breaks and tabs one space, other control characters removed, the ends trimmed, at most
/// `max` characters (then `[...]`). True when it was cut.
pub fn one_line(text: &str, max: usize) -> (String, bool) {
    let clean: String = text.chars().filter_map(|c| if matches!(c, '\n' | '\r' | '\t') { Some(' ') } else if c.is_control() { None } else { Some(c) }).collect();
    let clean = clean.trim();
    let mut out: String = clean.chars().take(max).collect();
    let cut = out.len() < clean.len();
    if cut {
        out.push_str("[...]");
    }
    (out, cut)
}

/// Why the document stopped being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Characters,
    Cells,
}

pub struct Grid<'l> {
    limits: &'l Limits,
    out: String,
    chars: usize,
    /// Non-empty cells kept in the document.
    cells: u64,
    stop: Option<Stop>,
    /// The section being written (`sheet 2 "Budget"`), for the cut note.
    label: String,
    stopped_in: String,
    rows_in_section: u64,
    past_edge: u64,
    out_of_order: u64,
    row_full: u64,
    long_cells: u64,
    row: Option<(u64, bool)>,
    kept: Vec<(u64, String)>,
}

impl<'l> Grid<'l> {
    pub fn new(limits: &'l Limits) -> Self {
        Self {
            limits,
            out: String::new(),
            chars: 0,
            cells: 0,
            stop: None,
            label: String::new(),
            stopped_in: String::new(),
            rows_in_section: 0,
            past_edge: 0,
            out_of_order: 0,
            row_full: 0,
            long_cells: 0,
            row: None,
            kept: Vec::new(),
        }
    }

    /// The answer is full: nothing more is read.
    pub fn stopped(&self) -> bool {
        self.stop.is_some()
    }

    /// One line of the answer, cut at the character cap (which then stops the document).
    pub fn line(&mut self, line: &str) {
        // A stop at the cell cap still prints the row it stopped in; the reader writes nothing after it.
        if self.stop == Some(Stop::Characters) {
            return;
        }
        let room = self.limits.output_chars.saturating_sub(self.chars);
        let n = line.chars().count();
        if n + 1 > room {
            let part: String = line.chars().take(room).collect();
            self.out.push_str(&part);
            self.chars = self.limits.output_chars;
            self.halt(Stop::Characters);
            return;
        }
        self.out.push_str(line);
        self.out.push('\n');
        self.chars += n + 1;
    }

    /// The reader dropped lines that would not have fitted: the answer is full and says where it was cut.
    pub fn overflow(&mut self) {
        self.chars = self.limits.output_chars;
        self.halt(Stop::Characters);
    }

    fn halt(&mut self, why: Stop) {
        self.stop.get_or_insert(why);
        self.stopped_in = self.label.clone();
    }

    /// A new section: its heading (after a blank line) and its label for the cut note.
    pub fn section(&mut self, heading: &str, label: String) {
        if self.stop.is_some() {
            return;
        }
        self.end_row();
        if !self.out.is_empty() {
            self.line("");
        }
        self.label = label;
        self.rows_in_section = 0;
        self.line(heading);
    }

    /// Ends the section: an empty one says so.
    pub fn end_section(&mut self) {
        self.end_row();
        if self.rows_in_section == 0 {
            self.line("(no cells with text)");
        }
    }

    /// Starts row `number` (from 1); the row before it is printed.
    pub fn row(&mut self, number: u64, hidden: bool) {
        self.end_row();
        self.row = Some((number, hidden));
    }

    /// Whether `row` and `col` are inside the sheet's edges.
    fn inside(&self, row: u64, col: u64) -> bool {
        (1..=self.limits.max_rows).contains(&row) && (1..=self.limits.max_cols).contains(&col)
    }

    /// The cell at column `col` (from 1) of the current row. `cut`: the reader already left part of its text out.
    pub fn cell(&mut self, col: u64, text: &str, cut: bool) {
        let Some((row, _)) = self.row else { return };
        if self.stop.is_some() {
            return;
        }
        let (mut clean, long) = one_line(text, self.limits.cell_chars);
        if clean.is_empty() && !cut {
            return;
        }
        if !self.inside(row, col) {
            self.past_edge = self.past_edge.saturating_add(1);
            return;
        }
        if self.kept.last().is_some_and(|(c, _)| *c >= col) {
            self.out_of_order = self.out_of_order.saturating_add(1);
            return;
        }
        if self.kept.len() >= self.limits.row_cells {
            self.row_full = self.row_full.saturating_add(1);
            return;
        }
        if self.cells >= self.limits.doc_cells {
            self.halt(Stop::Cells);
            return;
        }
        if cut && !long {
            clean.push_str("[...]");
        }
        if cut || long {
            self.long_cells = self.long_cells.saturating_add(1);
        }
        self.cells += 1;
        self.kept.push((col, clean.replace('|', "\\|")));
    }

    /// The same non-empty cell `n` times from column `col`: printed at most as many times as there are columns left and the caps allow, the
    /// rest counted by arithmetic, never by a loop over `n`.
    pub fn repeated(&mut self, col: u64, n: u64, text: &str) {
        let room = self.limits.max_cols.saturating_add(1).saturating_sub(col);
        let print = n.min(room).min(self.limits.row_cells as u64);
        self.past_edge = self.past_edge.saturating_add(n - n.min(room));
        self.row_full = self.row_full.saturating_add(n.min(room) - print);
        for i in 0..print {
            if self.stop.is_some() {
                return;
            }
            self.cell(col.saturating_add(i), text, false);
        }
    }

    /// Cells counted as past the sheet's edge without being looked at (an ods row repeated past the last row).
    pub fn count_past_edge(&mut self, n: u64) {
        self.past_edge = self.past_edge.saturating_add(n);
    }

    /// Prints the current row, if it kept a cell.
    pub fn end_row(&mut self) {
        let Some((number, hidden)) = self.row.take() else { return };
        let kept = std::mem::take(&mut self.kept);
        let Some(first) = kept.first().map(|(c, _)| *c) else { return };
        let mut line = number.to_string();
        if hidden {
            line.push_str(" (hidden)");
        }
        if first > 1 {
            line.push_str(&format!(" (from {})", col_name(first)));
        }
        line.push_str(": ");
        let mut fields: Vec<String> = Vec::with_capacity(kept.len());
        let mut prev = first - 1;
        for (col, text) in kept {
            let gap = col - prev - 1;
            match gap {
                0 => {}
                1..=3 => fields.extend((0..gap).map(|_| String::new())),
                n => fields.push(format!("({n} empty)")),
            }
            fields.push(text);
            prev = col;
        }
        line.push_str(&fields.join(" | "));
        self.rows_in_section += 1;
        self.line(&line);
    }

    /// The text, and the notes of what the caps left out. `next`: the sheets to ask for after a cut (`3-5`).
    pub fn finish(mut self, notes: &mut Notes, next: Option<&str>) -> String {
        self.end_row();
        let l = self.limits;
        if self.past_edge > 0 {
            notes.left_out.push(format!("{} cells past row {} or column {}: not printed", self.past_edge, l.max_rows, col_name(l.max_cols)));
        }
        if self.out_of_order > 0 {
            notes.left_out.push(format!("{} cells out of order in their row: not printed", self.out_of_order));
        }
        if self.row_full > 0 {
            notes.left_out.push(format!("{} cells past {} in one row: not printed", self.row_full, l.row_cells));
        }
        if self.long_cells > 0 {
            notes.left_out.push(format!("{} cells longer than {} characters: cut with [...]", self.long_cells, l.cell_chars));
        }
        if let Some(why) = self.stop {
            let what = match why {
                Stop::Characters => format!("{} characters", l.output_chars),
                Stop::Cells => format!("{} cells", l.doc_cells),
            };
            let ask = next.map(|n| format!("; ask for pages: {n}")).unwrap_or_default();
            notes.cut = Some(format!("cut at {what} in {}: the rest is not read{ask}", self.stopped_in));
        }
        self.out.trim_end().to_string()
    }
}
