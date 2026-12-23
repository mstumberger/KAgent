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
    /// More cells were looked at (written or not) than one call does.
    Work,
}

/// One kept run of a row: its first column, how many times its text stands there (1 for a single cell), the text cleaned and escaped.
struct Kept {
    col: u64,
    n: u64,
    text: String,
}

/// The separator between two fields of a row (` | `).
const SEP: usize = 3;

#[cfg(test)]
thread_local! {
    /// The most characters one grid of this thread held at once (the answer plus the row being built), for the tests of the memory bound.
    static MAX_HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The most characters the last grid of this thread held at once.
#[cfg(test)]
pub fn max_held() -> usize {
    MAX_HELD.with(std::cell::Cell::get)
}

pub struct Grid<'l> {
    limits: &'l Limits,
    out: String,
    chars: usize,
    /// Non-empty cells kept in the document.
    cells: u64,
    /// Cells looked at, written or not (the work budget, `Limits::cells_looked_at`).
    looked: u64,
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
    kept: Vec<Kept>,
    /// Cells in `kept` (a run counts its `n`), the characters the row's line will take, and whether the row already reaches the end of the
    /// answer (its line is then printed cut and nothing more is read).
    kept_cells: usize,
    row_chars: usize,
    row_at_end: bool,
    /// The most characters held at once (the answer plus the row), for the tests.
    held_max: usize,
}

impl<'l> Grid<'l> {
    pub fn new(limits: &'l Limits) -> Self {
        Self {
            limits,
            out: String::new(),
            chars: 0,
            cells: 0,
            looked: 0,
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
            kept_cells: 0,
            row_chars: 0,
            row_at_end: false,
            held_max: 0,
        }
    }

    /// The answer is full (or the row being built reaches its end): nothing more is read.
    pub fn stopped(&self) -> bool {
        self.stop.is_some() || self.row_at_end
    }

    /// One line of the answer, cut at the character cap (which then stops the document).
    pub fn line(&mut self, line: &str) {
        // A stop at the cell cap still prints the row it stopped in; the reader writes nothing after it.
        if matches!(self.stop, Some(Stop::Characters)) {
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
        if self.stop.is_none() {
            self.stop = Some(why);
            self.stopped_in = self.label.clone();
        }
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
        // The row's number and labels (`12 (hidden): `), counted as the line will print them.
        self.row_chars = number.to_string().len() + 2 + if hidden { 9 } else { 0 };
    }

    /// Whether `row` and `col` are inside the sheet's edges.
    fn inside(&self, row: u64, col: u64) -> bool {
        (1..=self.limits.max_rows).contains(&row) && (1..=self.limits.max_cols).contains(&col)
    }

    /// The characters left in the answer for the row being built (its line and its line break).
    fn room(&self) -> usize {
        self.limits.output_chars.saturating_sub(self.chars).saturating_sub(self.row_chars).saturating_sub(1)
    }

    /// The checks that cost nothing, in order, before any text work: the work budget, the edges, the order, the row and the document caps.
    /// True when `n` cells from column `col` may be kept; a refusal is counted.
    fn admit(&mut self, row: u64, col: u64, n: u64) -> bool {
        self.looked = self.looked.saturating_add(1);
        if self.looked > self.limits.cells_looked_at {
            self.halt(Stop::Work);
            return false;
        }
        if !self.inside(row, col) {
            self.past_edge = self.past_edge.saturating_add(n);
            return false;
        }
        if self.kept.last().is_some_and(|k| k.col.saturating_add(k.n - 1) >= col) {
            self.out_of_order = self.out_of_order.saturating_add(n);
            return false;
        }
        if self.kept_cells >= self.limits.row_cells {
            self.row_full = self.row_full.saturating_add(n);
            return false;
        }
        if self.cells >= self.limits.doc_cells {
            self.halt(Stop::Cells);
            return false;
        }
        true
    }

    /// The cell text cleaned for the row (one line, `|` escaped), cut to `room` characters when the answer ends inside it, and the gap to the
    /// kept run before it. `None` when it prints nothing.
    fn clean(&mut self, text: &str, cut: bool) -> Option<String> {
        let (mut clean, long) = one_line(text, self.limits.cell_chars);
        if clean.is_empty() && !cut {
            return None;
        }
        if cut && !long {
            clean.push_str("[...]");
        }
        if cut || long {
            self.long_cells = self.long_cells.saturating_add(1);
        }
        Some(clean.replace('|', "\\|"))
    }

    /// Keeps `n` copies of `text` from column `col`, as many as the answer has room for: past the room the row is printed cut and the
    /// document stops. Never more than one copy of the text is held.
    fn keep(&mut self, col: u64, n: u64, text: String) {
        // What the line prints before this run: `(from C)` before the first one, else the separator and the gap's empty fields.
        let lead = match self.kept.last() {
            None if col > 1 => 8 + col_name(col).len(),
            None => 0,
            Some(k) => match col - k.col - k.n {
                gap @ 0..=3 => (gap as usize + 1) * SEP,
                gap => 2 * SEP + format!("({gap} empty)").len(),
            },
        };
        let len = text.chars().count();
        let room = self.room().saturating_sub(lead);
        // Copies that fit whole, and then one more that crosses the end of the answer (the line is cut inside it).
        let fit = if len > room { 0 } else { 1 + ((room - len) / (len + SEP)) as u64 };
        let doc_left = self.limits.doc_cells - self.cells;
        let row_left = (self.limits.row_cells - self.kept_cells) as u64;
        if n > row_left {
            self.row_full = self.row_full.saturating_add(n - row_left);
        }
        let wanted = n.min(row_left);
        let mut times = wanted.min(doc_left);
        if times > fit {
            times = fit + 1;
            self.row_at_end = true;
        }
        let run = lead + len + (times as usize - 1) * (len + SEP);
        self.row_chars = self.row_chars.saturating_add(run);
        self.cells += times;
        self.kept_cells += times as usize;
        self.held_max = self.held_max.max(self.chars + self.row_chars);
        self.kept.push(Kept { col, n: times, text });
        if wanted > doc_left && !self.row_at_end {
            self.halt(Stop::Cells);
        }
    }

    /// The cell at column `col` (from 1) of the current row. `cut`: the reader already left part of its text out.
    pub fn cell(&mut self, col: u64, text: &str, cut: bool) {
        let Some((row, _)) = self.row else { return };
        if self.stopped() || (text.is_empty() && !cut) || !self.admit(row, col, 1) {
            return;
        }
        if let Some(clean) = self.clean(text, cut) {
            self.keep(col, 1, clean);
        }
    }

    /// The same non-empty cell `n` times from column `col`: cleaned once, kept once with its count, as many times as there are columns left,
    /// the caps and the room in the answer allow; the rest counted by arithmetic, never by a loop over `n`.
    pub fn repeated(&mut self, col: u64, n: u64, text: &str) {
        let Some((row, _)) = self.row else { return };
        let room = self.limits.max_cols.saturating_add(1).saturating_sub(col);
        let inside = n.min(room);
        self.past_edge = self.past_edge.saturating_add(n - inside);
        if self.stopped() || inside == 0 || text.is_empty() || !self.admit(row, col, inside) {
            return;
        }
        if let Some(clean) = self.clean(text, false) {
            self.keep(col, inside, clean);
        }
    }

    /// Cells counted as past the sheet's edge without being looked at (an ods row repeated past the last row).
    pub fn count_past_edge(&mut self, n: u64) {
        self.past_edge = self.past_edge.saturating_add(n);
    }

    /// Prints the current row, if it kept a cell: the line is built once, at most as long as the room left in the answer.
    pub fn end_row(&mut self) {
        let Some((number, hidden)) = self.row.take() else { return };
        let kept = std::mem::take(&mut self.kept);
        self.kept_cells = 0;
        self.row_chars = 0;
        let at_end = std::mem::take(&mut self.row_at_end);
        let Some(first) = kept.first().map(|k| k.col) else { return };
        let mut line = number.to_string();
        if hidden {
            line.push_str(" (hidden)");
        }
        if first > 1 {
            line.push_str(&format!(" (from {})", col_name(first)));
        }
        line.push_str(": ");
        let mut prev = first - 1;
        let mut fields = 0usize;
        let mut field = |line: &mut String, text: &str| {
            if fields > 0 {
                line.push_str(" | ");
            }
            line.push_str(text);
            fields += 1;
        };
        for k in &kept {
            match k.col - prev - 1 {
                0 => {}
                gap @ 1..=3 => (0..gap).for_each(|_| field(&mut line, "")),
                gap => field(&mut line, &format!("({gap} empty)")),
            }
            for _ in 0..k.n {
                field(&mut line, &k.text);
            }
            prev = k.col + k.n - 1;
        }
        self.rows_in_section += 1;
        self.held_max = self.held_max.max(self.chars + line.chars().count());
        if at_end {
            // The row reached the end of the answer: the line is cut there and the document stops.
            let room = self.limits.output_chars.saturating_sub(self.chars);
            if line.chars().count() < room {
                self.line(&line);
                self.overflow();
                return;
            }
        }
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
        #[cfg(test)]
        MAX_HELD.with(|m| m.set(self.held_max.max(self.chars)));
        if let Some(why) = self.stop {
            let what = match why {
                Stop::Characters => format!("{} characters", l.output_chars),
                Stop::Cells => format!("{} cells", l.doc_cells),
                Stop::Work => format!("{} cells looked at (the document holds more cells than are read in one call)", l.cells_looked_at),
            };
            let ask = next.map(|n| format!("; ask for pages: {n}")).unwrap_or_default();
            notes.cut = Some(format!("cut at {what} in {}: the rest is not read{ask}", self.stopped_in));
        }
        self.out.trim_end().to_string()
    }
}
