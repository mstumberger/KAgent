//! The text of one pptx part (office-documents.md section 3.5): a slide or a notes slide by one pass of the scanner, the comments part and the
//! comment authors. Names are matched by local name (prefixes vary). The names of elements and attributes here are from the schema as
//! remembered, not confirmed in documentation, except `a:t`, `p:cmLst`, `p:text` and `p:cmAuthor name`.

use std::collections::HashMap;

use super::office_grid::one_line;
use super::office_grid::hidden_flag;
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
    /// `mc:AlternateContent` blocks met: one version was read, the other not (said in a note).
    pub alternates: usize,
}

/// The namespace prefixes a viewer of today knows in `mc:Choice Requires` (from the schema as remembered, not confirmed in documentation; a
/// prefix is the document's own name for a namespace, so this is the reviewer's rule, not a proof). A Choice that requires anything else is
/// what an older viewer skips: the Fallback is what the owner sees, so that is what is read.
pub const KNOWN_REQUIRES: &[&str] = &["a14", "a15", "a16", "p14", "p15", "p16", "v", "wps", "wpg", "wpc", "wpi", "wp14", "w14", "w15", "w16", "m", "o", "x14", "x15", "c14"];

/// Whether a `Requires` value names only prefixes a viewer knows.
pub fn known_requires(v: Option<&str>) -> bool {
    v.is_some_and(|r| !r.trim().is_empty() && r.split_whitespace().all(|p| KNOWN_REQUIRES.contains(&p)))
}

/// The objects whose `cNvPr hidden` hides them and what is in them (from the schema as remembered, not confirmed in documentation).
fn is_object(local: &str) -> bool {
    matches!(local, "sp" | "grpSp" | "graphicFrame" | "pic" | "cxnSp")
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
    // Elements open (outside skipped ones); the objects open, each with its depth and whether it is hidden; the alternate blocks open, each
    // with its depth and whether a Choice was taken.
    let (mut depth, mut alternates) = (0usize, 0usize);
    let mut objs: Vec<(usize, bool)> = Vec::new();
    let mut alts: Vec<(usize, bool)> = Vec::new();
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
                    // `show` is not confirmed in documentation: absent, `1` and `true` show the slide, any other value hides it (failing closed).
                    hidden = local_name(name) == "sld" && attrs.get("show").is_some_and(|v| v != "1" && v != "true");
                }
                let local = local_name(name);
                if !empty {
                    if is_object(local) {
                        objs.push((depth, false));
                    }
                    if local == "AlternateContent" {
                        alts.push((depth, false));
                        alternates += 1;
                    }
                    depth += 1;
                }
                match local {
                    // One version of an alternate block: the Choice when a viewer knows what it requires, else the Fallback.
                    "Choice" if !empty => match alts.last_mut() {
                        Some((_, taken)) if !*taken && known_requires(attrs.get("Requires").as_deref()) => *taken = true,
                        _ => {
                            skip = 1;
                            depth -= 1;
                        }
                    },
                    "Fallback" if !empty && alts.last().is_some_and(|a| a.1) => {
                        skip = 1;
                        depth -= 1;
                    }
                    "cNvPr" => {
                        if let Some(o) = objs.last_mut() {
                            // `hidden` fails closed: any value but absent, `0` and `false` hides the object.
                            o.1 |= hidden_flag(attrs.get("hidden").as_deref());
                        }
                    }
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
            Event::End { name } => match end_of(local_name(name), &mut depth, &mut objs, &mut alts) {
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
                            let label = if objs.iter().any(|o| o.1) { "(hidden shape) " } else { "" };
                            if let Some(sink) = sink {
                                for line in cur.split('\n') {
                                    sink.push_labelled(line, label);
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
                        let label = if objs.iter().any(|o| o.1) { "(hidden shape) " } else { "" };
                        if sp_depth > 0 {
                            shape.push_labelled(&line, label);
                        } else if mode == Mode::Slide {
                            out.push_labelled(&line, label);
                        }
                    }
                    row.clear();
                }
                "sp" if sp_depth > 0 => {
                    sp_depth -= 1;
                    if sp_depth == 0 && keep {
                        out.dropped |= shape.dropped;
                        // Already cleaned, escaped and labelled when the shape kept them.
                        for l in std::mem::take(&mut shape.items) {
                            out.keep_line(l);
                        }
                    }
                }
                _ => {}
            },
        }
    }
    Ok(Parsed { hidden, lines: out, alternates })
}

/// An element ends: the depth, and the object or alternate block it closes, are kept up to date. Returns the name, for the caller's match.
fn end_of<'n>(local: &'n str, depth: &mut usize, objs: &mut Vec<(usize, bool)>, alts: &mut Vec<(usize, bool)>) -> &'n str {
    *depth = depth.saturating_sub(1);
    if is_object(local) && objs.last().is_some_and(|o| o.0 == *depth) {
        objs.pop();
    }
    if local == "AlternateContent" && alts.last().is_some_and(|a| a.0 == *depth) {
        alts.pop();
    }
    local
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
