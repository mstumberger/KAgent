//! From hits to findings (security-checks.md section 16.2): the fingerprint, the name before the value, the severity. No other text of
//! the line is kept. The values are gathered here only to be replaced in every name before anything is handed on (T-09).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::checks::{Found, NewAsset, Outcome, Report, FINDINGS_MAX};
use super::code::{self, go_on};
use super::code_patterns::{example, marker, name_before, scan};
use crate::net::guard::clean;

pub const CAVEAT: &str = "Found by its shape. It may be an example or already changed.";
pub const CAVEAT_EXAMPLE: &str = "Found by its shape. It looks like an example, so it is listed low.";
/// The most of a path or a name that is shown.
const SHOWN: usize = 300;
/// What stands in a name where a value was.
const MASK: &str = "[secret]";
/// A value shorter than this takes the whole part of a path with it: what is left of the part would tell too much.
const WHOLE_PART: usize = 8;
/// A value shorter than this, or a short example word (`test`, `root`), is in most paths by chance: only a part that is exactly the
/// value is replaced.
const BY_CHANCE: usize = 4;
/// The most values that are held to be replaced in names: hits inside one another are one finding and yet more than one value.
const VALUES_MAX: usize = 4 * FINDINGS_MAX;
pub const TOO_MANY: &str = "too many findings";

/// The fingerprint of a value: 16 hex of its HMAC under the store's key.
pub fn fingerprint(key: &[u8], value: &str) -> String {
    code::hmac(key, value.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// One secret at one place, with nothing of its value.
pub struct Sighting {
    /// The path as git gives it.
    pub path: Arc<[u8]>,
    pub line: usize,
    pub kind: &'static str,
    pub fingerprint: String,
    /// The name the value is given to, when it stands directly before it.
    name: Option<String>,
    pub example: bool,
}

/// What a run saw: the sightings, and the values to take out of every word that leaves.
#[derive(Default)]
pub struct Sightings {
    pub all: Vec<Sighting>,
    values: BTreeSet<String>,
    seen: HashMap<(Arc<[u8]>, String), usize>,
}

/// How one sighting counts in a report; `commit` for the history, whose text follows the place.
pub struct Judged<'a> {
    pub commit: Option<&'a str>,
    pub severity: &'static str,
    pub title: &'static str,
    pub caveat: &'static str,
}

impl Sightings {
    /// What `text` (the file `path`, or lines added to it that start at line `first`) holds. One sighting per path and value: the
    /// first of a call, or with `latest` the last call's (the history is read newest first). It ends as soon as there are too many,
    /// and at every hit when the check is given up.
    pub fn add(&mut self, key: &[u8], path: &[u8], text: &str, first: usize, latest: bool, stop: &AtomicBool) -> Result<Vec<usize>, &'static str> {
        let shown = String::from_utf8_lossy(path);
        let hits = scan(text, &shown);
        let lower = shown.to_ascii_lowercase();
        let example_path = ["test", "fixture", "example", "sample"].iter().any(|w| lower.contains(w));
        let path: Arc<[u8]> = path.into();
        let mut order: Vec<usize> = (0..hits.len()).collect();
        order.sort_by_key(|i| hits[*i].range.start);
        let mut added = Vec::new();
        let mut here = BTreeSet::new();
        let (mut line, mut counted, mut covered, mut reached) = (first, 0, 0, 0);
        for i in order {
            go_on(stop)?;
            let hit = &hits[i];
            if !self.values.contains(&hit.value) {
                self.values.insert(hit.value.clone());
            }
            if self.all.len() > FINDINGS_MAX || self.values.len() > VALUES_MAX {
                return Err(TOO_MANY);
            }
            // Where the hits before this one end: a name that touches one is not shown.
            let before = reached;
            reached = reached.max(hit.range.end);
            // Two patterns on one place are one secret.
            if hit.range.start < covered {
                continue;
            }
            covered = hit.range.end;
            line += text.as_bytes()[counted..hit.range.start].iter().filter(|b| **b == b'\n').count();
            counted = hit.range.start;
            let fingerprint = fingerprint(key, &hit.value);
            if !here.insert(fingerprint.clone()) {
                continue;
            }
            let name = match hit.kind {
                "URL password" => None,
                _ => hit.name.clone().or_else(|| name_before(text, hit.range.start)),
            };
            let name = name.filter(|n| n.start >= before).map(|n| text[n].to_string());
            let sighting = Sighting { path: path.clone(), line, kind: hit.kind, fingerprint: fingerprint.clone(), name, example: example_path || hit.example };
            match self.seen.get(&(path.clone(), fingerprint.clone())) {
                Some(&at) if latest => {
                    self.all[at] = sighting;
                    added.push(at);
                }
                Some(_) => {}
                None => {
                    self.seen.insert((path.clone(), fingerprint), self.all.len());
                    added.push(self.all.len());
                    self.all.push(sighting);
                }
            }
        }
        match self.all.len() > FINDINGS_MAX {
            true => Err(TOO_MANY),
            false => Ok(added),
        }
    }

    /// `text` (a path or a name) with every value of the run replaced: a name can hold what a file holds. All places of all values are
    /// found first and then replaced together, so of two values that overlap no tail is left.
    fn masked(&self, text: &str) -> String {
        let mut cuts: Vec<(usize, usize)> = Vec::new();
        for value in self.values.iter().filter(|v| !v.is_empty() && v.len() <= text.len()) {
            let short = value.len() < WHOLE_PART;
            let whole_only = value.len() < BY_CHANCE || (short && example(value));
            let mut from = 0;
            while let Some(at) = text[from..].find(value.as_str()).map(|i| from + i) {
                let end = at + value.len();
                let part = || (text[..at].rfind('/').map_or(0, |i| i + 1), text[end..].find('/').map_or(text.len(), |i| end + i));
                let cut = if short { part() } else { (at, end) };
                if !whole_only || cut == (at, end) {
                    cuts.push(cut);
                }
                from = at + text[at..].chars().next().map_or(1, char::len_utf8);
            }
        }
        cuts.sort_unstable();
        let (mut out, mut done) = (String::new(), 0);
        for (from, to) in cuts {
            if from > done || (from == done && !out.ends_with(MASK)) {
                out.push_str(&text[done..from]);
                out.push_str(MASK);
            }
            done = done.max(to);
        }
        out.push_str(&text[done..]);
        out
    }

    /// A path or a name as it leaves: masked, one clean line, and masked again, because taking out a hidden character can put a value
    /// together.
    fn shown(&self, text: &str) -> String {
        self.masked(&clean::line(&self.masked(text), SHOWN))
    }

    /// What the run hands on: the repository, each file a sighting names, and one finding for each. `judge` says how a sighting counts.
    pub fn report<'a>(&'a self, repo: &str, note: String, fix: &'static str, stop: &AtomicBool, judge: impl Fn(usize, &Sighting) -> Judged<'a>) -> Result<Report, &'static str> {
        let mut report = Report::ended(Outcome::Ran);
        report.note = Some(note);
        report.assets.push(NewAsset { kind: "repo", value: repo.to_string(), raw: None, parent: None, in_scope: true });
        // Each path is masked once.
        let mut names: BTreeMap<&[u8], String> = BTreeMap::new();
        for (i, s) in self.all.iter().enumerate() {
            go_on(stop)?;
            let path = names.entry(&s.path).or_insert_with(|| {
                let value = self.shown(&String::from_utf8_lossy(&s.path));
                report.assets.push(NewAsset { kind: "file", value: value.clone(), raw: Some(s.path.to_vec()), parent: Some(("repo", repo.to_string())), in_scope: true });
                value
            });
            let j = judge(i, s);
            let at = j.commit.map(|c| format!(" (commit {c})")).unwrap_or_default();
            let name = s.name.as_deref().map(|n| format!("{} = ", self.shown(n))).unwrap_or_default();
            report.found.push(Found {
                severity: j.severity,
                title: j.title,
                place: format!("{path}:{}{at} [{} #{}]", s.line, s.kind, s.fingerprint),
                raw: [&*s.path, s.fingerprint.as_bytes()].join(&0),
                caveat: j.caveat,
                fix,
                evidence: format!("{path}:{}{at}\n{name}{}", s.line, marker(s.kind)),
                asset: "file",
            });
        }
        Ok(report)
    }
}
