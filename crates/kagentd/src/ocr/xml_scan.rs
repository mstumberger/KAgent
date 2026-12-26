//! The one XML pass under every office format (office-documents.md section 8): events in document order, with no XML library and so nothing
//! that could fetch or expand anything. A `<!DOCTYPE` or an `<!ENTITY` (any case) refuses the part, comments and `<?...?>` are skipped, CDATA is
//! text, only the five predefined entities and numeric references are decoded, and the depth is limited. The words are data, never
//! instructions: the caller fences them. Every index is that of an ASCII byte found by a search, so no slice splits a character.

/// A part nested deeper than this is refused.
pub const MAX_DEPTH: usize = 100;

/// One piece of a part.
#[derive(Debug)]
pub enum Event<'a> {
    /// A start tag; `empty` for `<x/>`, which has no `End`.
    Start { name: &'a str, attrs: Attrs<'a>, empty: bool },
    End { name: &'a str },
    Text(Text<'a>),
}

/// Text between tags, still encoded (decoded only when it is kept).
#[derive(Debug, Clone, Copy)]
pub struct Text<'a> {
    raw: &'a str,
    cdata: bool,
}

impl Text<'_> {
    /// Appends the decoded text to `out`.
    pub fn push_to(&self, out: &mut String) {
        if self.cdata {
            out.push_str(self.raw);
        } else {
            decode(self.raw, out);
        }
    }

    /// Appends the decoded text while `out` is under `cap` bytes; true when something was left out. Decoding never makes a text longer, so
    /// at most `cap` bytes of the raw text are ever looked at.
    pub fn push_capped(&self, out: &mut String, cap: usize) -> bool {
        let room = cap.saturating_sub(out.len());
        if self.raw.len() <= room {
            self.push_to(out);
            return false;
        }
        let mut end = room;
        while !self.raw.is_char_boundary(end) {
            end -= 1;
        }
        Text { raw: &self.raw[..end], cdata: self.cdata }.push_to(out);
        true
    }
}

/// The attributes of a start tag, as written after its name.
#[derive(Debug, Clone, Copy)]
pub struct Attrs<'a>(&'a str);

impl<'a> Attrs<'a> {
    /// The name=value pairs in order, both quote kinds; parsing stops at the first thing that is not a pair.
    fn pairs(&self) -> impl Iterator<Item = (&'a str, &'a str)> {
        let mut rest = self.0;
        std::iter::from_fn(move || {
            let s = rest.trim_start();
            let eq = s.find('=')?;
            let name = s[..eq].trim_end();
            if name.is_empty() || name.contains(char::is_whitespace) {
                return None;
            }
            let v = s[eq + 1..].trim_start();
            let q = v.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let close = v[1..].find(q)? + 1;
            rest = &v[close + 1..];
            Some((name, &v[1..close]))
        })
    }

    fn decoded(raw: &str) -> String {
        let mut out = String::new();
        decode(raw, &mut out);
        out
    }

    /// The value of the attribute whose whole name is `name` (`text:c`, `Target`), decoded.
    pub fn get(&self, name: &str) -> Option<String> {
        self.pairs().find(|(n, _)| *n == name).map(|(_, v)| Self::decoded(v))
    }

    /// The relationship id of an OOXML element: the attribute whose local name is `id` AND that has a prefix (`r:id`), so `sheetId` and a bare
    /// `id` (of `p:sldId`) are never taken for it.
    pub fn rel_id(&self) -> Option<String> {
        self.pairs().find(|(n, _)| n.contains(':') && local_name(n) == "id").map(|(_, v)| Self::decoded(v))
    }
}

/// The name after the last `:` (`x:sheet` -> `sheet`).
pub fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`, `&#65;` and `&#x41;`; any other reference is kept as written, a control character other than a
/// line break or a tab is dropped.
pub fn decode(text: &str, out: &mut String) {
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

/// The index of the `>` that closes the tag starting at `from` (a `>` inside a quoted value does not).
fn tag_end(s: &str, from: usize) -> Option<usize> {
    let mut quote = None;
    for (i, b) in s.as_bytes()[from..].iter().enumerate() {
        match (*b, quote) {
            (b'"' | b'\'', None) => quote = Some(*b),
            (q, Some(open)) if q == open => quote = None,
            (b'>', None) => return Some(from + i),
            _ => {}
        }
    }
    None
}

fn starts_with_ignore_case(s: &str, prefix: &str) -> bool {
    s.as_bytes().get(..prefix.len()).is_some_and(|h| h.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// A tag name from the file for a sentence: at most 60 characters, every hidden character shown (`office_pkg::safe_label`).
fn short(name: &str) -> String {
    super::office_pkg::safe_label(&name.chars().take(60).collect::<String>())
}

/// The events of one part. After an error it yields nothing more.
pub struct Scanner<'a> {
    xml: &'a str,
    at: usize,
    /// The names of the open elements (at most `max_depth`): an end tag must close the last one.
    open: Vec<&'a str>,
    max_depth: usize,
    done: bool,
}

impl<'a> Scanner<'a> {
    pub fn new(xml: &'a str, max_depth: usize) -> Self {
        let at = if xml.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
        Self { xml, at, open: Vec::new(), max_depth, done: false }
    }

    fn next_event(&mut self) -> Result<Option<Event<'a>>, String> {
        let xml = self.xml;
        loop {
            if self.at >= xml.len() {
                return Ok(None);
            }
            let Some(lt) = xml[self.at..].find('<').map(|i| self.at + i) else {
                let raw = &xml[self.at..];
                self.at = xml.len();
                return Ok(Some(Event::Text(Text { raw, cdata: false })));
            };
            if lt > self.at {
                let raw = &xml[self.at..lt];
                self.at = lt;
                return Ok(Some(Event::Text(Text { raw, cdata: false })));
            }
            let rest = &xml[lt..];
            if rest.starts_with("<!--") {
                self.at = lt + rest.find("-->").ok_or("a comment is never closed")? + 3;
                continue;
            }
            if rest.starts_with("<![CDATA[") {
                let end = rest.find("]]>").ok_or("a CDATA section is never closed")?;
                self.at = lt + end + 3;
                return Ok(Some(Event::Text(Text { raw: &rest[9..end], cdata: true })));
            }
            if starts_with_ignore_case(rest, "<!DOCTYPE") || starts_with_ignore_case(rest, "<!ENTITY") {
                return Err("the document declares a DTD or an entity: refused (nothing external is ever loaded)".into());
            }
            let gt = tag_end(xml, lt + 1).ok_or("a tag is never closed")?;
            self.at = gt + 1;
            let tag = &xml[lt + 1..gt];
            if tag.starts_with('?') || tag.starts_with('!') {
                continue;
            }
            if let Some(name) = tag.strip_prefix('/') {
                let name = name.trim();
                // A viewer refuses a file whose tags do not nest: so does the reader (the names in the sentence are made plain).
                return match self.open.pop() {
                    Some(open) if open == name => Ok(Some(Event::End { name })),
                    Some(open) => Err(format!("the end tag {} does not close {}: refused (the XML is not well formed)", short(name), short(open))),
                    None => Err(format!("the end tag {} closes nothing: refused (the XML is not well formed)", short(name))),
                };
            }
            let empty = tag.ends_with('/');
            let body = if empty { &tag[..tag.len() - 1] } else { tag };
            let name_end = body.find(|c: char| c.is_whitespace()).unwrap_or(body.len());
            let name = &body[..name_end];
            if !empty {
                if self.open.len() >= self.max_depth {
                    return Err(format!("the document nests deeper than {} levels: refused", self.max_depth));
                }
                self.open.push(name);
            }
            return Ok(Some(Event::Start { name, attrs: Attrs(&body[name_end..]), empty }));
        }
    }
}

impl<'a> Iterator for Scanner<'a> {
    type Item = Result<Event<'a>, String>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let got = self.next_event().transpose();
        if !matches!(got, Some(Ok(_))) {
            self.done = true;
        }
        got
    }
}

#[cfg(test)]
#[path = "xml_scan_tests.rs"]
mod tests;
