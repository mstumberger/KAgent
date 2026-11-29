//! Text goals of the screen watch (screen-watch.md section 9): a goal that waits for words is classified ONCE at `start` by
//! this pure function, without a model, into a matcher. Everything else stays a picture goal. The matching is `text_read.rs`.

use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

/// A compiled regular expression of a goal may not be bigger than this (bytes).
pub const REGEX_LIMIT: usize = 100_000;
/// An unquoted word group after `when ... appears` has at most this many words; after `says` or `the word` this many.
const WORDS_APPEARS: usize = 3;
const WORDS_SAYS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    #[default]
    Picture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Over,
    Under,
}

/// What a text watch looks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Matcher {
    /// The words are on the screen (case-insensitive, whitespace-normalised).
    Contains { text: String },
    /// The words were seen and are absent in 2 looks in a row.
    Gone { text: String },
    /// A regular expression, compiled with a size limit.
    Regex { pattern: String, #[serde(default)] ignore_case: bool },
    /// The first number after a label crosses a threshold.
    Number { label: String, op: Op, value: f64 },
}

impl Matcher {
    /// In words, for the chip and for `status`.
    pub fn describe(&self) -> String {
        match self {
            Matcher::Contains { text } => format!("the words \"{text}\" appear"),
            Matcher::Gone { text } => format!("the words \"{text}\" are gone"),
            Matcher::Regex { pattern, ignore_case } => format!("/{pattern}/{} matches", if *ignore_case { "i" } else { "" }),
            Matcher::Number { label, op, value } => format!("the number after \"{label}\" is {} {value}", if *op == Op::Over { "over" } else { "under" }),
        }
    }

    /// The compiled expression of a `Regex` matcher.
    pub fn compile(pattern: &str, ignore_case: bool) -> Result<Regex, String> {
        RegexBuilder::new(pattern).size_limit(REGEX_LIMIT).case_insensitive(ignore_case).build().map_err(|e| {
            let why = e.to_string().lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
            format!("the regular expression /{pattern}/ is not valid or is too big ({why}): fix it or say the words in quotes instead.")
        })
    }
}

/// A goal as `start` runs it.
#[derive(Debug, Clone, PartialEq)]
pub enum Goal {
    Picture,
    Text(Matcher),
}

const QUOTED: &str = r#""[^"]+"|“[^”]+”|‘[^’]+’|(?:^|[\s(\[])'[^']+'"#;

fn re(src: &str) -> Regex {
    Regex::new(src).expect("static pattern")
}

/// The words of a quoted or unquoted group: quotes off, whitespace squeezed.
fn clean(x: &str) -> String {
    let x = x.trim();
    let x = x.trim_start_matches(|c: char| c.is_whitespace() || c == '(' || c == '[');
    let x = x.trim_matches(|c| matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’'));
    x.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_quoted(x: &str) -> bool {
    let x = x.trim();
    ["\"", "“", "‘", "'"].iter().any(|q| x.starts_with(q))
}

/// An unquoted group is words of a text goal only when it is short (a longer one is a description of a picture).
fn words_of(x: &str, max: usize) -> Option<String> {
    let text = clean(x);
    if text.is_empty() {
        return None;
    }
    if is_quoted(x) {
        return Some(text);
    }
    let text = text.split_whitespace().skip_while(|w| matches!(w.to_ascii_lowercase().as_str(), "the" | "a" | "an")).collect::<Vec<_>>().join(" ");
    (!text.is_empty() && text.split_whitespace().count() <= max).then_some(text)
}

/// The number written in `s` (`1,234.5`, `3.5`, `42`, `3,5`), or `None`.
pub fn parse_number(s: &str) -> Option<f64> {
    let s = s.trim();
    let t = if s.contains('.') {
        s.replace(',', "")
    } else if re(r"^-?\d{1,3}(,\d{3})+$").is_match(s) {
        s.replace(',', "")
    } else {
        s.replace(',', ".")
    };
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Classify a goal: a text goal with its matcher, or a picture goal. An invalid regular expression is the error that refuses the start.
pub fn classify(goal: &str) -> Result<Goal, String> {
    let goal = goal.split_whitespace().collect::<Vec<_>>().join(" ");
    // 1. A number after a label crossing a threshold.
    let number = re(&format!(r#"(?i)\b(?:the\s+)?(?:number|value)\s+(?:after|following|next\s+to)\s+(?P<label>{QUOTED}|.+?)\s+(?:(?:is|gets|goes|becomes|rises|drops|falls)\s+)*(?P<op>over|under|above|below|exceeds|greater\s+than|more\s+than|less\s+than|higher\s+than|lower\s+than)\s+(?P<n>-?\d[\d,]*(?:\.\d+)?)"#));
    if let Some(c) = number.captures(&goal) {
        let label = clean(&c["label"]);
        let value = parse_number(&c["n"]).ok_or_else(|| format!("\"{}\" is not a number: say the threshold as digits.", &c["n"]))?;
        let op = if matches!(c["op"].to_ascii_lowercase().split_whitespace().next().unwrap_or(""), "over" | "above" | "exceeds" | "greater" | "more" | "higher") { Op::Over } else { Op::Under };
        if !label.is_empty() {
            return Ok(Goal::Text(Matcher::Number { label, op, value }));
        }
    }
    // 2. A regular expression in slashes.
    if let Some(c) = re(r"(?:^|\s)/(\S(?:[^/\\]|\\.)*?)/(i?)(?:$|[\s.,;:!?)])").captures(&goal) {
        let (pattern, ignore_case) = (c[1].to_string(), &c[2] == "i");
        Matcher::compile(&pattern, ignore_case)?;
        return Ok(Goal::Text(Matcher::Regex { pattern, ignore_case }));
    }
    // 3. Words that go away.
    let gone = re(&format!(r#"(?i)\bwhen\s+(?:the\s+(?P<word>word|text|words)\s+)?(?P<x>{QUOTED}|.+?)\s+(?:is\s+gone|are\s+gone|is\s+no\s+longer\s+(?:shown|visible|there|displayed)|disappears?|goes\s+away|vanishes)\b"#));
    if let Some(c) = gone.captures(&goal) {
        if let Some(text) = words_of(&c["x"], if c.name("word").is_some() { WORDS_SAYS } else { WORDS_APPEARS }) {
            return Ok(Goal::Text(Matcher::Gone { text }));
        }
    }
    // 4. Words that appear.
    let says = re(&format!(r#"(?i)\bwhen\s+(?:it|this|the\s+\w+)\s+says\s+(?P<x>{QUOTED}|[^,.;:!?]+)"#));
    let word = re(&format!(r#"(?i)\bwhen\s+the\s+(?:word|words|text)\s+(?P<x>{QUOTED}|.+?)\s+(?:appears?|shows?(?:\s+up)?|is\s+(?:shown|displayed|visible))\b"#));
    let appears = re(&format!(r#"(?i)\bwhen\s+(?P<x>{QUOTED}|.+?)\s+(?:appears?|shows?(?:\s+up)?)\b"#));
    for (rx, max) in [(&says, WORDS_SAYS), (&word, WORDS_SAYS), (&appears, WORDS_APPEARS)] {
        if let Some(text) = rx.captures(&goal).and_then(|c| words_of(&c["x"], max)) {
            return Ok(Goal::Text(Matcher::Contains { text }));
        }
    }
    // 5. Quoted words anywhere.
    if let Some(m) = re(QUOTED).find(&goal) {
        let text = clean(m.as_str());
        if !text.is_empty() {
            return Ok(Goal::Text(Matcher::Contains { text }));
        }
    }
    Ok(Goal::Picture)
}
