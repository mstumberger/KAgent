//! The report of a research and what the code checks in it (research.md section 3). Pure. The model writes sentences and names claims by their
//! number; the sources, their addresses and "Not verified" are written here.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::sites::site_of;

/// A page that was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub url: String,
    pub host: String,
    pub title: String,
    pub read_at: chrono::DateTime<chrono::Utc>,
    /// SHA-256 of the page's text: the page itself is not kept.
    pub sha256: String,
    /// Only the first part was read: the page is longer.
    pub cut: bool,
}

/// A claim whose quote stands on its page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    /// Index into the sources.
    pub source: usize,
    /// Index into the sub-questions.
    pub sub_question: usize,
    pub text: String,
    /// The page's own characters.
    pub quote: String,
}

/// One statement of the report. `claims` are numbers from 1.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    pub text: String,
    #[serde(default)]
    pub claims: Vec<usize>,
    /// Numbers in the text that are in none of its claims' quotes. `finish` sets it anew, whatever a model wrote here.
    #[serde(default)]
    pub not_in_source: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub title: String,
    pub points: Vec<Point>,
}

/// What the model answers in the last step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Draft {
    pub answer: Vec<Point>,
    pub findings: Vec<Section>,
    #[serde(default)]
    pub disagree: Vec<Point>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub question: String,
    pub answer: Vec<Point>,
    pub findings: Vec<Section>,
    pub disagree: Vec<Point>,
    pub claims: Vec<Claim>,
    pub sources: Vec<Source>,
    /// "Not verified", made by the code.
    pub open: Vec<String>,
}

/// What the steps know besides the draft, for "Not verified".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gathered {
    pub question: String,
    pub sub_questions: Vec<String>,
    pub claims: Vec<Claim>,
    pub sources: Vec<Source>,
    /// Quotes that were not on their page.
    pub lost_quotes: usize,
    /// What went wrong or was left out, one sentence each.
    pub notes: Vec<String>,
}

/// A model's or a page's text on one line, at most `max` characters, without control and hidden characters.
pub fn line(text: &str, max: usize) -> String {
    let hidden = |c: char| matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let shown: String = text.chars().filter(|c| !hidden(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let one = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    one.chars().take(max).collect::<String>() + "..."
}

/// An address in text, which a window would make a link.
pub fn has_address(word: &str) -> bool {
    let w = word.to_lowercase();
    w.contains("://") || w.contains("www.") || w.contains("mailto:") || w.contains("](")
}

/// The model's sentence: one line, every address in it taken out, and every citation mark it wrote itself (`[9]`, `[1, 2]`, `[1-3]`): the marks of a
/// statement are its `claims`, written by the code.
fn sentence(text: &str) -> String {
    let words = line(text, 1200);
    let plain = words.split(' ').map(|w| if has_address(w) { "(address removed)" } else { w }).collect::<Vec<_>>().join(" ");
    let mut out = String::with_capacity(plain.len());
    let mut rest = plain.as_str();
    while let Some(at) = rest.find('[') {
        let inside = rest[at + 1..].find(']').map(|end| &rest[at + 1..at + 1 + end]);
        match inside.filter(|m| m.chars().any(|c| c.is_ascii_digit()) && m.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | ' ' | '-' | '\u{2013}'))) {
            Some(mark) => {
                out.push_str(rest[..at].trim_end());
                rest = &rest[at + mark.len() + 2..];
            }
            None => {
                out.push_str(&rest[..=at]);
                rest = &rest[at + 1..];
            }
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// The numbers written in `text`, each in one form: `1,250`, `1.250` and `1 250` are `1250`; `5,2` and `5.2` are `5.2`.
fn numbers(text: &str) -> BTreeSet<String> {
    let chars: Vec<char> = text.chars().collect();
    let digits = |from: usize| chars[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let (mut out, mut i) = (BTreeSet::new(), 0);
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let first = digits(i);
        let mut groups = vec![chars[i..i + first].iter().collect::<String>()];
        let mut marks: Vec<char> = Vec::new();
        i += first;
        while i + 1 < chars.len() && matches!(chars[i], '.' | ',' | ' ' | '\u{A0}' | '\u{202F}' | '\u{2009}') {
            let n = digits(i + 1);
            let space = !matches!(chars[i], '.' | ',');
            // A space joins only groups of three ("10 000"), never two numbers beside each other.
            if n == 0 || (space && (n != 3 || first > 3)) {
                break;
            }
            marks.push(chars[i]);
            groups.push(chars[i + 1..i + 1 + n].iter().collect());
            i += 1 + n;
        }
        let threes = first <= 3 && groups[1..].iter().all(|g| g.len() == 3) && marks.windows(2).all(|m| m[0] == m[1]);
        out.insert(match (threes, groups.split_last()) {
            (false, Some((last, whole))) if !whole.is_empty() => format!("{}.{last}", whole.concat()),
            _ => groups.concat(),
        });
    }
    out
}

/// The draft made into the report: a claim number that does not exist is dropped, a statement left without one goes to "Not verified", a
/// number that is not in the quotes is marked, and addresses the model wrote are gone.
pub fn finish(draft: Draft, g: Gathered) -> Report {
    let mut open = Vec::new();
    let mut without = Vec::new();
    let mut check = |points: Vec<Point>| -> Vec<Point> {
        points
            .into_iter()
            .filter_map(|p| {
                let text = sentence(&p.text);
                let mut claims: Vec<usize> = p.claims.into_iter().filter(|n| (1..=g.claims.len()).contains(n)).collect();
                claims.sort_unstable();
                claims.dedup();
                if text.is_empty() {
                    return None;
                }
                if claims.is_empty() {
                    without.push(format!("No source: {text}"));
                    return None;
                }
                let held: BTreeSet<String> = claims.iter().flat_map(|n| numbers(&g.claims[n - 1].quote)).collect();
                let not_in_source = numbers(&text).difference(&held).cloned().collect();
                Some(Point { text, claims, not_in_source })
            })
            .collect()
    };
    let answer = check(draft.answer);
    let findings: Vec<Section> = draft.findings.into_iter().map(|s| Section { title: sentence(&s.title), points: check(s.points) }).filter(|s| !s.points.is_empty()).collect();
    let disagree = check(draft.disagree);

    for (i, q) in g.sub_questions.iter().enumerate() {
        if !g.claims.iter().any(|c| c.sub_question == i) {
            open.push(format!("Nothing found for: {}", line(q, 300)));
        }
    }
    open.extend(without);
    let points = || findings.iter().flat_map(|s| &s.points);
    let one_site = |p: &&Point| p.claims.iter().map(|n| site_of(&g.sources[g.claims[n - 1].source].host)).collect::<BTreeSet<_>>().len() == 1;
    let (alone, all) = (points().filter(one_site).count(), points().count());
    if alone > 0 {
        open.push(format!("{alone} of {all} findings rest on one site only."));
    }
    let odd = answer.iter().chain(points()).chain(&disagree).filter(|p| !p.not_in_source.is_empty()).count();
    if odd > 0 {
        open.push(odd_line(odd));
    }
    if g.lost_quotes > 0 {
        open.push(format!("{} {} dropped: the quoted words are not on the page.", g.lost_quotes, if g.lost_quotes == 1 { "claim was" } else { "claims were" }));
    }
    for s in g.sources.iter().filter(|s| s.cut) {
        open.push(format!("Only the first part was read of: {}", line(&s.title, 200)));
    }
    open.extend(g.notes);
    Report { question: g.question, answer, findings, disagree, claims: g.claims, sources: g.sources, open }
}

/// How the line about numbers that no quote holds ends.
const ODD: &str = "a number that is not in the quoted words.";

fn odd_line(odd: usize) -> String {
    format!("{odd} {} {ODD}", if odd == 1 { "statement has" } else { "statements have" })
}

/// Whether `line` is the daemon's own count line and not a sentence of the model's that ends in the same words.
fn is_odd_line(line: &str) -> bool {
    line.split_once(' ').and_then(|(n, _)| n.parse::<usize>().ok()).is_some_and(|n| line == odd_line(n))
}

/// Text for a Markdown file: its marks are plain characters.
fn md(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '!' | '~' | '&' | '$') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// What stands under every report (section 1).
pub const CHECKED: &str = "KAgent checked that each quote stands on its page. It did not check that the page is right.";

impl Report {
    /// Every text of the report through the daemon's redactor (section 5 rule 7): the question, the statements, the titles of the sections,
    /// "Not verified", the claims with their quotes, the titles of the pages and their addresses (an address can hold a token).
    ///
    /// The numbers "not in the source" were taken from the sentence before it was redacted, so a secret with digits stood there in
    /// pieces: they are kept only when the redacted sentence still has them, and the line that counts such statements is made anew.
    pub fn redacted(mut self, redact: &dyn Fn(&str) -> String) -> Self {
        let each = |texts: &mut dyn Iterator<Item = &mut String>| texts.for_each(|t| *t = redact(t));
        let point = |p: &mut Point| {
            p.text = redact(&p.text);
            let left = numbers(&p.text);
            p.not_in_source.retain(|n| left.contains(n));
            p.not_in_source.iter_mut().for_each(|n| *n = redact(n));
        };
        each(&mut std::iter::once(&mut self.question));
        self.answer.iter_mut().chain(&mut self.disagree).for_each(point);
        for s in &mut self.findings {
            s.title = redact(&s.title);
            s.points.iter_mut().for_each(point);
        }
        let odd = self.answer.iter().chain(self.findings.iter().flat_map(|s| &s.points)).chain(&self.disagree).filter(|p| !p.not_in_source.is_empty()).count();
        match self.open.iter().position(|o| is_odd_line(o)) {
            Some(at) if odd == 0 => drop(self.open.remove(at)),
            Some(at) => self.open[at] = odd_line(odd),
            None => {}
        }
        each(&mut self.open.iter_mut());
        each(&mut self.claims.iter_mut().flat_map(|c| [&mut c.text, &mut c.quote]));
        // An address can hold a token the daemon knows (`?key=...`): it is masked there as everywhere.
        each(&mut self.sources.iter_mut().flat_map(|s| [&mut s.title, &mut s.url]));
        self
    }

    /// The file of the button Save.
    pub fn markdown(&self) -> String {
        let point = |p: &Point| {
            let marks: String = p.claims.iter().map(|n| format!(" \\[{n}\\]")).collect();
            let odd = if p.not_in_source.is_empty() { String::new() } else { format!(" (not in the source: {})", p.not_in_source.join(", ")) };
            format!("{}{marks}{odd}\n", md(&p.text))
        };
        let mut out = format!("# {}\n\n", md(&line(&self.question, 1000)));
        for p in &self.answer {
            out.push_str(&format!("{}\n", point(p)));
        }
        for s in &self.findings {
            out.push_str(&format!("## {}\n\n", md(&s.title)));
            s.points.iter().for_each(|p| out.push_str(&format!("- {}", point(p))));
            out.push('\n');
        }
        if !self.disagree.is_empty() {
            out.push_str("## Where the sources disagree\n\n");
            self.disagree.iter().for_each(|p| out.push_str(&format!("- {}", point(p))));
            out.push('\n');
        }
        out.push_str("## Not verified\n\n");
        if self.open.is_empty() {
            out.push_str("- Nothing was left open.\n");
        }
        self.open.iter().for_each(|o| out.push_str(&format!("- {}\n", md(o))));
        out.push_str("\n## Sources\n\n");
        for (i, c) in self.claims.iter().enumerate() {
            let s = &self.sources[c.source];
            let title = if s.title.is_empty() { &s.host } else { &s.title };
            let url = s.url.replace('<', "%3C").replace('>', "%3E");
            out.push_str(&format!("- \\[{}\\] {}, <{url}>, read {}: \"{}\"\n", i + 1, md(&line(title, 200)), s.read_at.format("%Y-%m-%d %H:%M UTC"), md(&line(&c.quote, 400))));
        }
        out.push_str(&format!("\n{CHECKED}\n"));
        out
    }
}

#[cfg(test)]
mod tests;
