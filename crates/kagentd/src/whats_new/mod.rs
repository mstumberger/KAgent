//! What is new (docs/specs/whats-new.md section 7, api.md section 32): the list that `scripts/whats-new.py` makes from the entry files is
//! embedded here, checked when it is read and served by `GET /api/whats-new`. The text is repository text and still DATA: what could
//! become markup, a link, a widget or a remote picture is refused again here (the generator refuses it first, the page a third time).

pub mod http;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// Made by `scripts/whats-new.py` from `docs/whats-new/<version>/`; `include_str!` ties it to the binary that serves it.
const LIST: &str = include_str!("../../../../docs/whats-new/list.json");

/// The areas of the list, in the order of the generator: `ORDER` of `scripts/whats_new_entries.py` (a new area is added in both; the test that parses the
/// shipped list fails when only the generator knows it).
const AREAS: [&str; 11] = [
    "Voice", "Chat and conversations", "Models and providers", "Tickets and the desk", "Workflows and coding agents", "Window and look",
    "Settings and safety", "The machine", "Network", "Time, calendar and markets", "Other programs",
];
const MORE: &str = "More";

/// Control characters (C0, DEL, C1) and invisible ones (soft hyphen, zero width, bidi, line and paragraph separators, tags) as code point
/// ranges: the same table as `REFUSED_RANGES` of `scripts/whats_new_entries.py` and `isPlain` of `web/src/whatsNew.ts`; the test walks
/// `scripts/fixtures/whats-new-hostile.json` so the three cannot drift.
const REFUSED_RANGES: [(u32, u32); 14] = [
    (0x00, 0x1F), (0x7F, 0x9F), (0xAD, 0xAD), (0x600, 0x605), (0x61C, 0x61C), (0x6DD, 0x6DD), (0x70F, 0x70F), (0x180E, 0x180E),
    (0x200B, 0x200F), (0x2028, 0x202E), (0x2060, 0x206F), (0xFEFF, 0xFEFF), (0xFFF9, 0xFFFB), (0xE0000, 0xE007F),
];

const MAX_TITLE: usize = 60;
const MAX_TEXT: usize = 300;
const MAX_STEP: usize = 120;
const MAX_LINE: usize = 400;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WhatsNew {
    pub installed: String,
    pub versions: Vec<Version>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Version {
    pub version: String,
    pub summaries: Vec<Summary>,
    pub features: Vec<Feature>,
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Summary {
    pub area: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Feature {
    pub id: String,
    pub area: String,
    pub title: String,
    pub text: String,
    pub steps: Vec<String>,
    pub pictures: Vec<String>,
    pub not_tried: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Line {
    pub area: String,
    pub text: String,
    pub not_tried: bool,
}

/// Why a string of the list is refused, or `None`: empty, a backtick, `<`, an image or a link, an em dash, a remote address, a widget
/// directive at its start, a control character or a line break, or too long.
pub fn refusal(text: &str, max: usize) -> Option<String> {
    if text.trim().is_empty() {
        return Some("it is empty".into());
    }
    for (bad, why) in [("`", "a backtick"), ("<", "a '<'"), ("![", "an image"), ("](", "a link"), ("\u{2014}", "an em dash")] {
        if text.contains(bad) {
            return Some(format!("it holds {why}"));
        }
    }
    if text.to_ascii_lowercase().contains("http") {
        return Some("it holds a remote address".into());
    }
    if text.starts_with("::") {
        return Some("it starts with '::' (a widget directive)".into());
    }
    if text.chars().any(|c| REFUSED_RANGES.iter().any(|&(lo, hi)| (lo..=hi).contains(&(c as u32)))) {
        return Some("it holds a control or invisible character or a line break".into());
    }
    if text.chars().count() > max {
        return Some(format!("it is longer than {max} characters"));
    }
    None
}

fn plain(where_: &str, text: &str, max: usize) -> Result<(), String> {
    refusal(text, max).map_or(Ok(()), |why| Err(format!("{where_}: {why}")))
}

fn area(where_: &str, a: &str) -> Result<(), String> {
    if AREAS.contains(&a) || a == MORE {
        Ok(())
    } else {
        Err(format!("{where_}: '{a}' is not an area"))
    }
}

/// `[a-z0-9-]` and at most `max` long.
fn name_ok(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `vN.N.N` as numbers, or `None`.
fn number(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.strip_prefix('v')?.split('.');
    let n = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    it.next().is_none().then_some(n)
}

/// The rules of the list (whats-new.md sections 2 and 7.2) that the daemon holds again after the generator.
pub fn validate(list: &WhatsNew) -> Result<(), String> {
    let Some(first) = list.versions.first() else {
        return Err("the list holds no version".into());
    };
    if list.installed != first.version {
        return Err(format!("installed '{}' is not the newest version '{}'", list.installed, first.version));
    }
    let mut last: Option<(u64, u64, u64)> = None;
    for v in &list.versions {
        let n = number(&v.version).ok_or_else(|| format!("'{}' is not a version like v0.0.3", v.version))?;
        if last.is_some_and(|l| l <= n) {
            return Err(format!("{} is not older than the version before it: newest first", v.version));
        }
        last = Some(n);
        for s in &v.summaries {
            area(&v.version, &s.area)?;
            plain(&format!("{} summary of {}", v.version, s.area), &s.text, MAX_LINE)?;
        }
        for (i, l) in v.lines.iter().enumerate() {
            let w = format!("{} line {}", v.version, i + 1);
            area(&w, &l.area)?;
            plain(&w, &l.text, MAX_LINE)?;
        }
        for f in &v.features {
            let w = format!("{} feature {}", v.version, f.id);
            if !name_ok(&f.id, 48) || f.id == "version" {
                return Err(format!("{w}: not a valid id"));
            }
            area(&w, &f.area)?;
            plain(&format!("{w} title"), &f.title, MAX_TITLE)?;
            plain(&format!("{w} text"), &f.text, MAX_TEXT)?;
            if !(1..=6).contains(&f.steps.len()) {
                return Err(format!("{w}: 1 to 6 steps"));
            }
            for (i, s) in f.steps.iter().enumerate() {
                plain(&format!("{w} step {}", i + 1), s, MAX_STEP)?;
            }
            if f.pictures.len() > 3 {
                return Err(format!("{w}: 0 to 3 pictures"));
            }
            for p in &f.pictures {
                if !name_ok(p, 64) || !p.starts_with(&f.id) {
                    return Err(format!("{w}: picture '{p}' is not a name of a-z, 0-9 and '-' that starts with the id"));
                }
            }
        }
    }
    Ok(())
}

/// Parse and check a list: an unknown field, a wrong shape or a refused string is an error that names where.
pub fn parse(text: &str) -> Result<WhatsNew, String> {
    let list: WhatsNew = serde_json::from_str(text).map_err(|e| format!("the list does not parse: {e}"))?;
    validate(&list)?;
    Ok(list)
}

/// What the daemon serves for the embedded text: the list when it is valid, else an empty one and one line in the log. The route never
/// answers an error for it (a list that is not valid is a defect of the build, which a test of the shipped list catches first).
fn read(text: &str) -> WhatsNew {
    parse(text).unwrap_or_else(|why| {
        tracing::warn!(target: "kagentd::whats_new", "the embedded list of what is new is not valid, serving an empty one: {why}");
        WhatsNew { installed: String::new(), versions: Vec::new() }
    })
}

/// The embedded list, read once.
pub fn shipped() -> &'static WhatsNew {
    static READ: OnceLock<WhatsNew> = OnceLock::new();
    READ.get_or_init(|| read(LIST))
}

/// The installed version for `GET /api/state` (`null` when the list is empty: the page then shows nothing and says no notice).
pub fn installed() -> Option<&'static str> {
    Some(shipped().installed.as_str()).filter(|v| !v.is_empty())
}
