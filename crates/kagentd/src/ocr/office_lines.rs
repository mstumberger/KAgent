//! The lines of a slide or a page (office-documents.md sections 3.5 and 3.6): kept under a character budget, so a hostile file never
//! makes the reader hold more than the answer could show, and printed through the grid in one order: the text, `Notes:`, `Comments:`.

use super::office_grid::{one_line, Grid};

#[cfg(test)]
thread_local! {
    /// Calls of `Lines::push` on this thread, for the test that a repeated row ends in one step.
    pub static PUSHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Lines of text, at most `cap` characters in all; a line that crosses the cap is kept (the grid cuts it and says so), later ones are not.
pub struct Lines {
    pub items: Vec<String>,
    chars: usize,
    cap: usize,
    line_max: usize,
    /// A line was refused because the lines were full.
    pub dropped: bool,
}

impl Lines {
    pub fn new(cap: usize, line_max: usize) -> Self {
        Self {
            items: Vec::new(),
            chars: 0,
            cap,
            line_max,
            dropped: false,
        }
    }

    /// False when the lines are full: nothing more is wanted.
    pub fn full(&self) -> bool {
        self.chars >= self.cap
    }

    /// One line (breaks and tabs made spaces, an empty line dropped). True only when the line was kept: false when the lines are full or
    /// the line is empty, so a caller that repeats a line never loops without filling the lines.
    pub fn push(&mut self, line: &str) -> bool {
        self.push_labelled(line, "")
    }

    /// `push` with the reader's own label before the line (`(hidden shape) `); the file's text is escaped (`plain_line`), the label is not.
    pub fn push_labelled(&mut self, line: &str, label: &str) -> bool {
        #[cfg(test)]
        PUSHES.with(|p| p.set(p.get() + 1));
        if self.full() {
            self.dropped = true;
            return false;
        }
        let (text, _) = one_line(line, self.line_max);
        if text.is_empty() {
            return false;
        }
        let text = format!("{label}{}", plain_line(&text));
        self.chars = self.chars.saturating_add(text.chars().count() + 1);
        self.items.push(text);
        true
    }
}

/// A line of the file's text that could pass for one of the reader's own lines (`## Slide`, `Notes:`, `Comments:`, a `(...)` note, a `- `
/// comment, or a `\` it starts with itself) gets a `\` before it, so the file cannot forge the answer's structure.
pub fn plain_line(line: &str) -> String {
    let forged = ["## ", "(", "- ", "Notes:", "Comments:", "\\"].iter().any(|p| line.starts_with(p));
    if forged {
        format!("\\{line}")
    } else {
        line.to_string()
    }
}

impl Lines {
    /// A line another `Lines` already cleaned, escaped and labelled (a shape's, moved into the slide's).
    pub fn keep_line(&mut self, line: String) -> bool {
        if self.full() {
            self.dropped = true;
            return false;
        }
        self.chars = self.chars.saturating_add(line.chars().count() + 1);
        self.items.push(line);
        true
    }
}

/// What one slide or page holds.
pub struct Page {
    pub text: Lines,
    pub notes: Lines,
    pub comments: Vec<String>,
}

impl Page {
    pub fn new(cap: usize, line_max: usize) -> Self {
        Self { text: Lines::new(cap, line_max), notes: Lines::new(cap, line_max), comments: Vec::new() }
    }

    /// Prints the page through the grid; an empty slide says so.
    pub fn print(&self, grid: &mut Grid) {
        if self.text.items.is_empty() {
            grid.line("(no text on this slide)");
        }
        for l in &self.text.items {
            grid.line(l);
        }
        let mut dropped = self.text.dropped;
        for (title, lines) in [("Notes:", &self.notes.items), ("Comments:", &self.comments)] {
            if !lines.is_empty() {
                grid.line(title);
                for l in lines {
                    grid.line(l);
                }
            }
        }
        dropped |= self.notes.dropped;
        // Lines that did not fit were never kept: the answer is cut here, and says so.
        if dropped {
            grid.overflow();
        }
    }
}
