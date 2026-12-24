//! How the grid keeps a row (office-documents.md sections 2.1 and 4): the checks that cost nothing first, then the text work, then as many copies
//! of a cell as the answer has room for; and the marks a viewer would not show (hidden columns, cells under a merge). A child of `office_grid`,
//! so it shares the grid's fields.

use super::{col_name, one_line, Grid, Kept, Stop, MAX_MERGES, SEP};

impl Grid<'_> {
    /// Columns `from` to `to` (inclusive) of this section are hidden: their cells are printed with `(hidden column)`.
    pub fn hide_columns(&mut self, from: u64, to: u64) {
        if from > to {
            return;
        }
        if self.hidden_cols.len() >= self.limits.rels {
            self.cols_over = true;
            return;
        }
        self.hidden_cols.push((from, to));
        self.cols_sorted = false;
    }

    /// A merged area of this section: its cells other than the first are printed with `(under a merge)` (a viewer shows only the first).
    pub fn merge(&mut self, area: (u64, u64, u64, u64)) {
        if self.merges.len() >= MAX_MERGES {
            self.merges_over = true;
            return;
        }
        self.merges.push(area);
    }

    /// Whether column `col` is hidden, and the first column from which that may change (at most `end`).
    pub(super) fn col_segment(&mut self, col: u64, end: u64) -> (bool, u64) {
        if !self.cols_sorted {
            self.hidden_cols.sort_unstable();
            let mut merged: Vec<(u64, u64)> = Vec::with_capacity(self.hidden_cols.len());
            for &(a, b) in &self.hidden_cols {
                match merged.last_mut() {
                    Some(last) if a <= last.1.saturating_add(1) => last.1 = last.1.max(b),
                    _ => merged.push((a, b)),
                }
            }
            self.hidden_cols = merged;
            self.cols_sorted = true;
        }
        let i = self.hidden_cols.partition_point(|r| r.1 < col);
        match self.hidden_cols.get(i) {
            Some(&(a, b)) if a <= col => (true, b.saturating_add(1).min(end)),
            Some(&(a, _)) => (false, a.min(end)),
            None => (false, end),
        }
    }

    /// A cell other than the first of a merged area (looked up only for a cell that is kept: at most `doc_cells` times `MAX_MERGES`).
    pub(super) fn under_merge(&self, row: u64, col: u64) -> bool {
        self.merges.iter().any(|&(r1, c1, r2, c2)| (r1..=r2).contains(&row) && (c1..=c2).contains(&col) && (row, col) != (r1, c1))
    }

    /// Whether `row` and `col` are inside the sheet's edges.
    pub(super) fn inside(&self, row: u64, col: u64) -> bool {
        (1..=self.limits.max_rows).contains(&row) && (1..=self.limits.max_cols).contains(&col)
    }

    /// The characters left in the answer for the row being built (its line and its line break).
    pub(super) fn room(&self) -> usize {
        self.limits.output_chars.saturating_sub(self.chars).saturating_sub(self.row_chars).saturating_sub(1)
    }

    /// The checks that cost nothing, in order, before any text work: the work budget, the edges, the order, the row and the document caps.
    /// True when `n` cells from column `col` may be kept; a refusal is counted.
    pub(super) fn admit(&mut self, row: u64, col: u64, n: u64) -> bool {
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
    pub(super) fn clean(&mut self, text: &str, cut: bool) -> Option<String> {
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
    pub(super) fn keep(&mut self, col: u64, n: u64, text: String) {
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
}
