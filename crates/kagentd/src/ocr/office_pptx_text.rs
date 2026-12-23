//! The text of one pptx part (office-documents.md section 3.5): a slide or a notes slide by one pass of the scanner, the comments part and the
//! comment authors. Names are matched by local name (prefixes vary). The names of elements and attributes here are from the schema as
//! remembered, not confirmed in documentation, except `a:t`, `p:cmLst`, `p:text` and `p:cmAuthor name`.

use std::collections::HashMap;

use super::office_grid::one_line;
use super::office_lines::Lines;
use super::office_pkg::{safe_label, Limits, Notes};
use super::office_xlsx_parts::cell_cap;
use super::xml_scan::{local_name, Event, Scanner, MAX_DEPTH};

/// Which part is read: a slide keeps every shape except the number, date and footer placeholders; a notes slide only the body placeholder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Slide,
    Notes,
}

pub struct Parsed {
    pub hidden: bool,
    pub lines: Lines,
}

fn flag(v: Option<String>) -> bool {
    v.is_some_and(|v| v == "1" || v == "true")
}

/// The paragraphs of a slide or notes part, one line each; a table row is one line, its cells joined by ` | `.
pub fn text_of(xml: &str, part: &str, mode: Mode, limits: &Limits) -> Result<Parsed, String> {
    let cap = cell_cap(limits);
    let mut out = Lines::new(limits.output_chars, limits.cell_chars);
    let mut hidden = false;
    // The shape being read is held until its end, because `p:ph` (which says whether to keep it) comes before its text.
    let (mut shape, mut sp_depth, mut keep) = (Lines::new(limits.output_chars, limits.cell_chars), 0usize, false);
    let (mut skip, mut first) = (0usize, true);
    let (mut in_p, mut in_t, mut cur, mut cut) = (false, 0usize, String::new(), false);
    let (mut cell, mut merged, mut row): (Option<String>, bool, Vec<String>) = (None, false, Vec::new());
    for event in Scanner::new(xml, MAX_DEPTH) {
        let event = event.map_err(|e| format!("{part}: {e}"))?;
        if skip > 0 {
            match event {
                Event::Start { empty: false, .. } => skip += 1,
                Event::End { .. } => skip -= 1,
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start { name, attrs, empty } => {
                if std::mem::take(&mut first) {
                    // `show="0"` is not confirmed in documentation.
                    hidden = local_name(name) == "sld" && attrs.get("show").is_some_and(|v| v == "0" || v == "false");
                }
                match local_name(name) {
                    // The copy of a drawing for older readers: the same words are in the choice.
                    "Fallback" if !empty => skip = 1,
                    "sp" if !empty => {
                        sp_depth += 1;
                        if sp_depth == 1 {
                            shape = Lines::new(limits.output_chars, limits.cell_chars);
                            keep = mode == Mode::Slide;
                        }
                    }
                    "ph" if sp_depth > 0 => {
                        let kind = attrs.get("type").unwrap_or_default();
                        keep = match mode {
                            Mode::Slide => !matches!(kind.as_str(), "sldNum" | "dt" | "ftr"),
                            Mode::Notes => kind == "body",
                        };
                    }
                    "p" if !empty => {
                        in_p = true;
                        cur.clear();
                        cut = false;
                    }
                    "t" if in_p && !empty => in_t += 1,
                    "br" if in_p => cur.push(if cell.is_some() { ' ' } else { '\n' }),
                    "tr" if !empty => row.clear(),
                    "tc" => {
                        merged = flag(attrs.get("hMerge")) || flag(attrs.get("vMerge"));
                        if empty {
                            if !merged {
                                row.push(String::new());
                            }
                        } else {
                            cell = Some(String::new());
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(t) => {
                if in_p && in_t > 0 && t.push_capped(&mut cur, cap) {
                    cut = true;
                }
            }
            Event::End { name } => match local_name(name) {
                "t" if in_t > 0 => in_t -= 1,
                "p" if in_p => {
                    in_p = false;
                    if cut {
                        cur.push_str("[...]");
                    }
                    match cell.as_mut() {
                        Some(c) => {
                            if !c.is_empty() {
                                c.push(' ');
                            }
                            c.push_str(&cur);
                        }
                        None => {
                            let sink = if sp_depth > 0 { Some(&mut shape) } else if mode == Mode::Slide { Some(&mut out) } else { None };
                            if let Some(sink) = sink {
                                for line in cur.split('\n') {
                                    sink.push(line);
                                }
                            }
                        }
                    }
                }
                "tc" => {
                    if let Some(c) = cell.take() {
                        if !merged {
                            row.push(c.trim().to_string());
                        }
                    }
                }
                "tr" => {
                    while row.last().is_some_and(String::is_empty) {
                        row.pop();
                    }
                    if !row.is_empty() {
                        let line = row.join(" | ");
                        if sp_depth > 0 {
                            shape.push(&line);
                        } else if mode == Mode::Slide {
                            out.push(&line);
                        }
                    }
                    row.clear();
                }
                "sp" if sp_depth > 0 => {
                    sp_depth -= 1;
                    if sp_depth == 0 && keep {
                        out.dropped |= shape.dropped;
                        for l in std::mem::take(&mut shape.items) {
                            out.push(&l);
                        }
                    }
                }
                _ => {}
            },
        }
    }
    Ok(Parsed { hidden, lines: out })
}

/// The comment authors of `ppt/commentAuthors.xml` by id, at most `limits.authors` read.
pub fn authors(xml: &str, part: &str, limits: &Limits) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    for event in Scanner::new(xml, MAX_DEPTH) {
        let Event::Start { name, attrs, .. } = event.map_err(|e| format!("{part}: {e}"))? else { continue };
        if local_name(name) == "cmAuthor" && out.len() < limits.authors {
            // The first author of an id counts, as a list read in order would find it.
            out.entry(attrs.get("id").unwrap_or_default()).or_insert_with(|| safe_label(&attrs.get("name").unwrap_or_default()));
        }
    }
    Ok(out)
}

/// The comments of one slide as `- Author: text`, at most `limits.comments` (the rest counted in `notes`).
pub fn comments(xml: &str, part: &str, who: &HashMap<String, String>, limits: &Limits, notes: &mut Notes) -> Result<Vec<String>, String> {
    let cap = cell_cap(limits);
    let (mut lines, mut over) = (Vec::new(), 0u64);
    // The comment being read: its author's id and its text.
    let mut comment: Option<(String, String)> = None;
    let mut in_text = 0usize;
    for event in Scanner::new(xml, MAX_DEPTH) {
        match event.map_err(|e| format!("{part}: {e}"))? {
            Event::Start { name, attrs, empty } => match local_name(name) {
                "cm" if !empty => comment = Some((attrs.get("authorId").unwrap_or_default(), String::new())),
                "text" if comment.is_some() && !empty => in_text += 1,
                _ => {}
            },
            Event::Text(t) => {
                if let (Some((_, text)), true) = (comment.as_mut(), in_text > 0) {
                    t.push_capped(text, cap);
                }
            }
            Event::End { name } => match local_name(name) {
                "text" if in_text > 0 => in_text -= 1,
                "cm" => {
                    let Some((by, text)) = comment.take() else { continue };
                    if lines.len() >= limits.comments {
                        over += 1;
                        continue;
                    }
                    let name = who.get(&by).map(String::as_str).filter(|n| !n.is_empty());
                    let who = name.map(|n| format!("{n}: ")).unwrap_or_default();
                    lines.push(format!("- {who}{}", one_line(&text, limits.cell_chars).0));
                }
                _ => {}
            },
        }
    }
    if over > 0 {
        notes.left_out.push(format!("{over} comments past {} in one slide: not read", limits.comments));
    }
    Ok(lines)
}
