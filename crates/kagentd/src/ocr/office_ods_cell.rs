//! One cell of an ods sheet (office-documents.md section 3.4): its paragraphs joined by a space, a nested table flattened into it, its
//! annotation kept apart as a comment, and the value attribute for a cell with no text. `table:formula` is never read.

use super::office_xml::spaces;
use super::xml_scan::Attrs;

/// The cell being read.
#[derive(Default)]
pub(super) struct Cell {
    pub(super) n: u64,
    pub(super) covered: bool,
    /// The value attribute, for a cell with no text.
    pub(super) value: Option<String>,
    pub(super) text: String,
    pub(super) cut: bool,
    pub(super) in_p: usize,
    /// Tables nested in the cell (flattened into its text), and elements being skipped.
    pub(super) nested: usize,
    pub(super) skip: usize,
    /// The annotation being read, and the one read.
    pub(super) note: Option<Note>,
    pub(super) done: Option<Note>,
}

#[derive(Default)]
pub(super) struct Note {
    pub(super) author: String,
    pub(super) in_author: bool,
    pub(super) text: String,
    pub(super) in_p: usize,
    /// Elements open inside the annotation.
    pub(super) depth: usize,
}

/// The value attribute of a cell by its `office:value-type` (ODF 1.3 Part 3 19.389).
pub(super) fn value_of(attrs: &Attrs) -> Option<String> {
    let key = match attrs.get("office:value-type")?.as_str() {
        "float" | "percentage" | "currency" => "office:value",
        "date" => "office:date-value",
        "time" => "office:time-value",
        "boolean" => "office:boolean-value",
        "string" => "office:string-value",
        _ => return None,
    };
    attrs.get(key)
}

pub(super) fn cell_start(cell: &mut Cell, name: &str, attrs: &Attrs, empty: bool) {
    if cell.skip > 0 || cell.covered {
        cell.skip += usize::from(!empty);
        return;
    }
    if let Some(note) = cell.note.as_mut() {
        if empty {
            if matches!(name, "text:s" | "text:tab" | "text:line-break") && note.in_p > 0 {
                note.text.push(' ');
            }
            return;
        }
        match name {
            "dc:date" => cell.skip = 1,
            "dc:creator" => {
                note.in_author = true;
                note.depth += 1;
            }
            "text:p" | "text:h" => {
                if !note.text.is_empty() {
                    note.text.push(' ');
                }
                note.in_p += 1;
                note.depth += 1;
            }
            _ => note.depth += 1,
        }
        return;
    }
    match name {
        // Its author and text (`dc:creator` not confirmed in documentation), never part of the cell's text.
        "office:annotation" if !empty => cell.note = Some(Note::default()),
        "table:table" if !empty => cell.nested += 1,
        "text:p" | "text:h" if !empty => {
            separate(&mut cell.text);
            cell.in_p += 1;
        }
        "text:s" if cell.in_p > 0 => cell.text.push_str(&" ".repeat(spaces(attrs))),
        "text:tab" | "text:line-break" if cell.in_p > 0 => cell.text.push(' '),
        _ => {}
    }
}

/// An end tag inside a cell; true when it ends the cell itself.
pub(super) fn cell_end(cell: &mut Cell, name: &str) -> bool {
    if cell.skip > 0 {
        cell.skip -= 1;
        return false;
    }
    if let Some(note) = cell.note.as_mut() {
        if note.depth == 0 {
            cell.done = cell.note.take();
            return false;
        }
        note.depth -= 1;
        match name {
            "dc:creator" => note.in_author = false,
            "text:p" | "text:h" => note.in_p = note.in_p.saturating_sub(1),
            _ => {}
        }
        return false;
    }
    match name {
        "table:table" if cell.nested > 0 => cell.nested -= 1,
        "table:table-cell" | "table:covered-table-cell" if cell.nested > 0 => separate(&mut cell.text),
        "table:table-cell" | "table:covered-table-cell" => return true,
        "text:p" | "text:h" => cell.in_p = cell.in_p.saturating_sub(1),
        _ => {}
    }
    false
}

/// One space between two pieces of a cell's text (paragraphs, the cells of a nested table), never two.
fn separate(text: &mut String) {
    if !text.is_empty() && !text.ends_with(' ') {
        text.push(' ');
    }
}
