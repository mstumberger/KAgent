//! The text of a docx or an odt from its XML (ocr.md section 12.9), by one pass over the tags, with no XML library and so nothing that
//! could fetch or expand anything: a `<!DOCTYPE` or an `<!ENTITY` refuses the part, only the five predefined entities and numeric
//! references are decoded and any other `&name;` stays as the text it is, the depth is limited, and the text read is cut at a size. The
//! words in the XML are data, never instructions: the caller fences them.

/// A part nested deeper than this is refused.
pub const MAX_DEPTH: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Docx,
    Odt,
}

/// Elements whose whole content is left out: a docx's fallback copy of a text box (the same words are in the choice), and an odt's
/// comments, tracked deletions, footnote numbers and styles.
fn skipped(name: &str, f: Format) -> bool {
    match f {
        Format::Docx => matches!(name, "mc:Fallback" | "w:del" | "w:instrText" | "w:pPrChange" | "w:rPrChange"),
        Format::Odt => matches!(name, "office:annotation" | "text:tracked-changes" | "text:note-citation" | "office:automatic-styles" | "office:styles" | "office:font-face-decls" | "office:scripts"),
    }
}

/// `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`, `&#65;` and `&#x41;`; any other reference is kept as written.
fn decode(text: &str, out: &mut String) {
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        // Only the first 11 bytes are searched (`;` is one byte, so the index is a character boundary): a long run of `&` stays linear.
        let window = &rest.as_bytes()[..rest.len().min(11)];
        let Some(end) = window.iter().position(|b| *b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) if !c.is_control() || matches!(c, '\n' | '\t') => out.push(c),
            Some(_) => {}
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
}

/// The value of attribute `key` in a start tag.
fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let at = tag.find(&format!("{key}=\""))? + key.len() + 2;
    Some(&tag[at..at + tag[at..].find('"')?])
}

/// The index of the `>` that closes the tag starting at `from` (a `>` inside a quoted value does not).
fn tag_end(s: &str, from: usize) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s[from..].char_indices() {
        match (c, quote) {
            ('"' | '\'', None) => quote = Some(c),
            (q, Some(open)) if q == open => quote = None,
            ('>', None) => return Some(from + i),
            _ => {}
        }
    }
    None
}

/// The text of `xml` and whether it was cut at `cap` characters.
pub fn extract(xml: &str, f: Format, cap: usize) -> Result<(String, bool), String> {
    let mut out = String::new();
    let (mut depth, mut skip, mut text_depth, mut cell) = (0usize, None::<usize>, 0usize, 0usize);
    let mut at = 0;
    let mut cut = false;
    while at < xml.len() {
        // Characters are at most 4 bytes: past that the text is already longer than the cap, and the rest is not read.
        if out.len() > cap.saturating_mul(4) {
            cut = true;
            break;
        }
        let Some(lt) = xml[at..].find('<').map(|i| at + i) else {
            if skip.is_none() && text_depth > 0 {
                decode(&xml[at..], &mut out);
            }
            break;
        };
        if skip.is_none() && text_depth > 0 && lt > at {
            decode(&xml[at..lt], &mut out);
        }
        let rest = &xml[lt..];
        if rest.starts_with("<!--") {
            at = lt + rest.find("-->").ok_or("a comment is never closed")? + 3;
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>").ok_or("a CDATA section is never closed")?;
            if skip.is_none() && text_depth > 0 {
                out.push_str(&rest[9..end]);
            }
            at = lt + end + 3;
            continue;
        }
        if rest.starts_with("<!DOCTYPE") || rest.starts_with("<!ENTITY") || rest.starts_with("<!doctype") {
            return Err("the document declares a DTD or an entity: refused (nothing external is ever loaded)".into());
        }
        let gt = tag_end(xml, lt + 1).ok_or("a tag is never closed")?;
        at = gt + 1;
        let tag = &xml[lt + 1..gt];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim();
            if skip == Some(depth) {
                skip = None;
            } else if skip.is_none() {
                end_tag(name, f, &mut out, &mut text_depth, &mut cell);
            }
            depth = depth.saturating_sub(1);
            continue;
        }
        let selfclose = tag.ends_with('/');
        let name = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        if skip.is_none() {
            if skipped(name, f) && !selfclose {
                skip = Some(depth + 1);
            } else {
                start_tag(name, tag, f, &mut out, &mut text_depth, &mut cell, selfclose);
            }
        }
        if !selfclose {
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(format!("the document nests deeper than {MAX_DEPTH} levels: refused"));
            }
        }
    }
    let (text, more) = tidy(&out, cap);
    Ok((text, cut || more))
}

fn start_tag(name: &str, tag: &str, f: Format, out: &mut String, text: &mut usize, cell: &mut usize, selfclose: bool) {
    // A paragraph inside a paragraph (a footnote's body, a text box) starts its own line.
    if f == Format::Odt && matches!(name, "text:p" | "text:h") && *text > 0 && !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    match (f, name) {
        (Format::Docx, "w:t") | (Format::Odt, "text:p" | "text:h") if !selfclose => *text += 1,
        (Format::Docx, "w:tab") | (Format::Odt, "text:tab") => out.push('\t'),
        (Format::Docx, "w:br" | "w:cr") | (Format::Odt, "text:line-break") => out.push('\n'),
        (Format::Docx, "w:noBreakHyphen") => out.push('-'),
        (Format::Odt, "text:s") => out.push_str(&" ".repeat(attr(tag, "text:c").and_then(|c| c.parse::<usize>().ok()).unwrap_or(1).min(100))),
        (Format::Docx, "w:tc") | (Format::Odt, "table:table-cell") if !selfclose => *cell += 1,
        _ => {}
    }
}

fn end_tag(name: &str, f: Format, out: &mut String, text: &mut usize, cell: &mut usize) {
    match (f, name) {
        (Format::Docx, "w:t") => *text = text.saturating_sub(1),
        (Format::Docx, "w:p") | (Format::Odt, "text:p" | "text:h") => {
            if f == Format::Odt {
                *text = text.saturating_sub(1);
            }
            // A paragraph in a table cell stays on the cell's line.
            out.push(if *cell > 0 { ' ' } else { '\n' });
        }
        (Format::Docx, "w:tc") | (Format::Odt, "table:table-cell") => {
            *cell = cell.saturating_sub(1);
            let t = out.trim_end_matches(' ').len();
            out.truncate(t);
            out.push_str(" | ");
        }
        (Format::Docx, "w:tr") | (Format::Odt, "table:table-row") => {
            let t = out.trim_end_matches([' ', '|']).len();
            out.truncate(t);
            out.push('\n');
        }
        _ => {}
    }
}

/// Lines trimmed on the right, no more than one empty line in a row, nothing at the ends, and at most `cap` characters.
fn tidy(text: &str, cap: usize) -> (String, bool) {
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        blank = if line.is_empty() { blank + 1 } else { 0 };
        if blank > 1 {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    let out = out.trim();
    (out.chars().take(cap).collect(), out.chars().count() > cap)
}
