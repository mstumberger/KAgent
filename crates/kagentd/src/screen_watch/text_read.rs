//! Matching of a text watch (screen-watch.md section 9): the lines OCR read against the matcher of the goal. Pure: the
//! tests give lines and read what comes out; no engine and no screen.

use regex::Regex;

use super::text::{parse_number, Matcher, Op};
use crate::ocr::{Line, LOW_CONFIDENCE};

/// What one look came to.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The goal is reached: the matched line.
    Hit(String),
    /// Possibly: the line of a near match or of a match that was hard to read. A model decides, when there is one.
    Near(String),
    /// Not reached: the note.
    Miss(String),
}

pub const NOT_SEEN: &str = "not seen yet";

/// A matcher and what it remembers between looks.
pub struct Reader {
    matcher: Matcher,
    re: Option<Regex>,
    /// `gone`: the words were seen, and in how many looks in a row they were absent since.
    seen: bool,
    absent: u32,
}

/// Lower case with the whitespace squeezed: how words are compared.
pub fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// The most edits a word group of this length may differ by and still be a near match: none under 4 letters.
pub fn max_distance(len: usize) -> usize {
    match len {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// The smallest edit distance of `needle` to any part of `hay` (Sellers' algorithm), at most `limit + 1`.
pub fn approx(hay: &str, needle: &str) -> usize {
    let (h, n): (Vec<char>, Vec<char>) = (hay.chars().collect(), needle.chars().collect());
    if n.is_empty() {
        return 0;
    }
    let mut prev: Vec<usize> = (0..=n.len()).collect();
    let mut best = prev[n.len()];
    for hc in &h {
        let mut cur = vec![0; n.len() + 1];
        for j in 1..=n.len() {
            let sub = prev[j - 1] + usize::from(*hc != n[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        best = best.min(cur[n.len()]);
        prev = cur;
    }
    best
}

impl Reader {
    pub fn new(matcher: &Matcher) -> Self {
        let re = match matcher {
            Matcher::Regex { pattern, ignore_case } => Matcher::compile(pattern, *ignore_case).ok(),
            _ => None,
        };
        Self { matcher: matcher.clone(), re, seen: false, absent: 0 }
    }

    /// Match the lines of one look.
    pub fn look(&mut self, lines: &[Line]) -> Outcome {
        match self.matcher.clone() {
            Matcher::Contains { text } => match found(lines, &text) {
                Found::Exact(l) => Outcome::Hit(l),
                Found::Near(l) => Outcome::Near(l),
                Found::No => Outcome::Miss(NOT_SEEN.into()),
            },
            Matcher::Gone { text } => self.gone(lines, &text),
            Matcher::Regex { .. } => self.regex(lines),
            Matcher::Number { label, op, value } => number(lines, &label, op, value),
        }
    }

    fn gone(&mut self, lines: &[Line], text: &str) -> Outcome {
        // A near match counts as there: the words are not gone because OCR read them badly.
        match found(lines, text) {
            Found::Exact(l) | Found::Near(l) => {
                self.seen = true;
                self.absent = 0;
                Outcome::Miss(format!("still shown: {l}"))
            }
            Found::No if !self.seen => Outcome::Miss(NOT_SEEN.into()),
            Found::No => {
                self.absent += 1;
                if self.absent >= 2 {
                    (self.seen, self.absent) = (false, 0);
                    Outcome::Hit(format!("\"{text}\" is gone"))
                } else {
                    Outcome::Miss("gone in one look, checking again".into())
                }
            }
        }
    }

    fn regex(&self, lines: &[Line]) -> Outcome {
        let Some(re) = &self.re else { return Outcome::Miss("the regular expression is not valid".into()) };
        let mut near = None;
        for l in lines.iter().filter(|l| re.is_match(&l.text)) {
            if l.confidence >= LOW_CONFIDENCE {
                return Outcome::Hit(l.text.clone());
            }
            near.get_or_insert(l.text.clone());
        }
        near.map_or_else(|| Outcome::Miss(NOT_SEEN.into()), Outcome::Near)
    }
}

enum Found {
    Exact(String),
    Near(String),
    No,
}

/// The words in the lines: an exact match on a line that was read with confidence is the best; a match on a hard-to-read line or
/// within a few edits is near.
fn found(lines: &[Line], text: &str) -> Found {
    let needle = norm(text);
    let allowed = max_distance(needle.chars().count());
    let mut near = None;
    for l in lines {
        let hay = norm(&l.text);
        if hay.contains(&needle) {
            if l.confidence >= LOW_CONFIDENCE {
                return Found::Exact(l.text.clone());
            }
            near.get_or_insert(l.text.clone());
        } else if allowed > 0 && approx(&hay, &needle) <= allowed {
            near.get_or_insert(l.text.clone());
        }
    }
    near.map_or(Found::No, Found::Near)
}

/// The first number after `label` on its line, else on the next line.
fn number(lines: &[Line], label: &str, op: Op, value: f64) -> Outcome {
    let (needle, digits) = (norm(label), Regex::new(r"-?\d[\d,]*(?:\.\d+)?").expect("static"));
    for (i, l) in lines.iter().enumerate() {
        let hay = norm(&l.text);
        let Some(at) = hay.find(&needle) else { continue };
        let after = &hay[at + needle.len()..];
        let found = digits.find(after).map(|m| (m.as_str().trim_end_matches(',').to_string(), l)).or_else(|| lines.get(i + 1).and_then(|n| digits.find(&norm(&n.text)).map(|m| (m.as_str().trim_end_matches(',').to_string(), n))));
        let Some((text, line)) = found else { return Outcome::Miss(format!("no number after \"{label}\" yet")) };
        let Some(v) = parse_number(&text) else { continue };
        let crossed = if op == Op::Over { v > value } else { v < value };
        return match (crossed, line.confidence >= LOW_CONFIDENCE) {
            (true, true) => Outcome::Hit(format!("{label}: {text}")),
            (true, false) => Outcome::Near(format!("{label}: {text}")),
            (false, _) => Outcome::Miss(format!("{label}: {text}")),
        };
    }
    Outcome::Miss(NOT_SEEN.into())
}
