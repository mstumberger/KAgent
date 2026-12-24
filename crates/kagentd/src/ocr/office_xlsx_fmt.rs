//! The number formats of an xlsx (office-documents.md section 3.3): which styles are dates or times, and a date serial as text. The token
//! rules of the format grammar (ECMA-376 Part 1 18.8.30) were not read: anything unclear stays the number as stored.

use chrono::{Duration, NaiveDate};

use super::office_pkg::{Limits, Notes};
use super::xml_scan::{local_name, Event, Scanner, MAX_DEPTH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumKind {
    Number,
    Date,
    DateTime,
    Time,
    /// `;;;` (every section empty): the cell shows nothing.
    Hidden,
}

/// A built-in format id (the facts' table, from the SDK's NumberingFormat page): 14-17 date, 18-21 time, 22 date and time, 45 and 47 time; 46
/// (`[h]:mm:ss`) is elapsed time and stays a number.
pub fn builtin(id: u32) -> NumKind {
    match id {
        14..=17 => NumKind::Date,
        18..=21 | 45 | 47 => NumKind::Time,
        22 => NumKind::DateTime,
        _ => NumKind::Number,
    }
}

/// A custom `formatCode`: quoted parts, `\x` escapes, `_x` and `*x` spacing and `[...]` brackets removed, then `y` or `d` is a date and `h` or
/// `s` a time (case-insensitive); `m` alone decides nothing. An elapsed form (`[h]`, `[m]`, `[s]`) stays a number.
pub fn classify(code: &str) -> NumKind {
    // Four empty sections (`;;;`) show nothing at all, text included (the section rule is from the format grammar as remembered).
    if code.len() >= 3 && code.chars().all(|c| c == ';') {
        return NumKind::Hidden;
    }
    let lower = code.to_ascii_lowercase();
    if ["[h", "[m", "[s"].iter().any(|e| lower.contains(e)) {
        return NumKind::Number;
    }
    let (mut date, mut time) = (false, false);
    let mut chars = lower.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                for q in chars.by_ref() {
                    if q == '"' {
                        break;
                    }
                }
            }
            '\\' | '_' | '*' => {
                chars.next();
            }
            '[' => {
                for q in chars.by_ref() {
                    if q == ']' {
                        break;
                    }
                }
            }
            'y' | 'd' => date = true,
            'h' | 's' => time = true,
            _ => {}
        }
    }
    match (date, time) {
        (true, true) => NumKind::DateTime,
        (true, false) => NumKind::Date,
        (false, true) => NumKind::Time,
        (false, false) => NumKind::Number,
    }
}

/// The kind of each style index (`cellXfs/xf` in order) from `xl/styles.xml`. At most `styles_xf` styles and `num_fmts` custom formats are
/// taken; the rest are numbers, said in a note.
pub fn styles(xml: &str, limits: &Limits, notes: &mut Notes) -> Result<Vec<NumKind>, String> {
    let (mut custom, mut xf_ids): (Vec<(u32, NumKind)>, Vec<u32>) = (Vec::new(), Vec::new());
    let (mut in_xfs, mut over) = (false, false);
    for event in Scanner::new(xml, MAX_DEPTH) {
        match event.map_err(|e| format!("xl/styles.xml: {e}"))? {
            Event::Start { name, attrs, empty } => match local_name(name) {
                "cellXfs" if !empty => in_xfs = true,
                "numFmt" => {
                    if custom.len() >= limits.num_fmts {
                        over = true;
                        continue;
                    }
                    if let (Some(id), Some(code)) = (attrs.get("numFmtId").and_then(|i| i.parse().ok()), attrs.get("formatCode")) {
                        custom.push((id, classify(&code)));
                    }
                }
                "xf" if in_xfs => {
                    if xf_ids.len() >= limits.styles_xf {
                        over = true;
                        continue;
                    }
                    xf_ids.push(attrs.get("numFmtId").and_then(|i| i.parse().ok()).unwrap_or(0));
                }
                _ => {}
            },
            Event::End { name } if local_name(name) == "cellXfs" => in_xfs = false,
            _ => {}
        }
    }
    if over {
        notes.left_out.push(format!("styles past {} or formats past {}: their numbers are shown as stored", limits.styles_xf, limits.num_fmts));
    }
    Ok(xf_ids.into_iter().map(|id| custom.iter().find(|(c, _)| *c == id).map_or_else(|| builtin(id), |(_, k)| *k)).collect())
}

/// The last serial that is a date (9999-12-31 in the 1900 system).
const LAST_SERIAL: f64 = 2_958_465.0;

/// A stored number `v` of a date or time style as text, or `None` for the number as stored. The arithmetic is the standard reading of Excel's
/// leap-year page (not confirmed in documentation): the 1900 system counts from 1899-12-30 for serials from 61 (below 61 the number is kept),
/// the 1904 system from 1904-01-01 (epoch not confirmed in documentation).
pub fn as_date(v: &str, kind: NumKind, date1904: bool) -> Option<String> {
    let serial: f64 = v.trim().parse().ok().filter(|s: &f64| s.is_finite() && *s >= 0.0 && *s <= LAST_SERIAL)?;
    let mut days = serial.floor();
    let mut secs = ((serial - days) * 86_400.0).round() as i64;
    if secs >= 86_400 {
        days += 1.0;
        secs = 0;
    }
    let time = format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60);
    if kind == NumKind::Time {
        return Some(time);
    }
    if !date1904 && serial < 61.0 {
        return None;
    }
    let epoch = if date1904 { NaiveDate::from_ymd_opt(1904, 1, 1)? } else { NaiveDate::from_ymd_opt(1899, 12, 30)? };
    let date = epoch.checked_add_signed(Duration::try_days(days as i64)?)?;
    match kind {
        NumKind::Date => Some(date.format("%Y-%m-%d").to_string()),
        NumKind::DateTime => Some(format!("{} {time}", date.format("%Y-%m-%d"))),
        NumKind::Time | NumKind::Number | NumKind::Hidden => None,
    }
}
