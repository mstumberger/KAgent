//! From hits to findings (security-checks.md section 16.2): the fingerprint, the line with every value replaced, the severity. The
//! values are gathered here only to be replaced everywhere before anything is handed on (T-09).

use std::collections::{BTreeSet, HashMap};

use super::checks::{Found, NewAsset};
use super::code;
use super::code_patterns::{scan, Hit};

pub const CAVEAT: &str = "Found by its shape. It may be an example or already changed.";
pub const CAVEAT_EXAMPLE: &str = "Found by its shape. It looks like an example, so it is listed low.";
/// Characters of a line kept before the first replaced value, and in all.
const BEFORE: usize = 60;
const SHOWN: usize = 160;

/// The fingerprint of a value: 16 hex of its HMAC under the store's key.
pub fn fingerprint(key: &[u8], value: &str) -> String {
    code::hmac(key, value.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// One secret at one place, with nothing of its value.
pub struct Sighting {
    /// The path as git gives it.
    pub path: Vec<u8>,
    pub line: usize,
    pub kind: &'static str,
    pub fingerprint: String,
    /// The line with the values replaced by their kind.
    excerpt: String,
    pub example: bool,
}

/// What a run saw: the sightings, and the values to take out of every word that leaves.
#[derive(Default)]
pub struct Sightings {
    pub all: Vec<Sighting>,
    values: BTreeSet<String>,
    seen: HashMap<(Vec<u8>, String), usize>,
}

/// The line of `text` that holds `at`, every range of `hits` that touches it replaced, cut around the first one.
fn excerpt(text: &str, at: usize, hits: &[Hit]) -> String {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let mut cuts: Vec<(usize, usize, &str)> = hits.iter().filter(|h| h.range.start < end && h.range.end > start).map(|h| (h.range.start.max(start), h.range.end.min(end), h.kind)).collect();
    cuts.sort_unstable_by_key(|c| c.0);
    let (mut out, mut done, mut first) = (String::new(), start, None);
    for (from, to, kind) in cuts {
        if from >= done {
            out.push_str(&text[done..from]);
            first.get_or_insert(out.chars().count());
            out.push_str(&format!("[secret: {kind}]"));
        }
        done = done.max(to);
    }
    out.push_str(&text[done..end]);
    let skip = first.unwrap_or(0).saturating_sub(BEFORE);
    out.chars().skip(skip).take(SHOWN).collect::<String>().trim().to_string()
}

impl Sightings {
    /// What `text` (the file `path`, or lines added to it that start at line `first`) holds. One sighting per path and value: the
    /// first of a call, or with `latest` the last call's (the history is read newest first).
    pub fn add(&mut self, key: &[u8], path: &[u8], text: &str, first: usize, latest: bool) -> Vec<usize> {
        let shown = String::from_utf8_lossy(path);
        let hits = scan(text, &shown);
        let lower = shown.to_ascii_lowercase();
        let example_path = ["test", "fixture", "example", "sample"].iter().any(|w| lower.contains(w));
        let mut order: Vec<usize> = (0..hits.len()).collect();
        order.sort_by_key(|i| hits[*i].range.start);
        let mut added = Vec::new();
        let mut here = BTreeSet::new();
        let (mut line, mut counted, mut covered) = (first, 0, 0);
        for i in order {
            let hit = &hits[i];
            self.values.insert(hit.value.clone());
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
            let sighting = Sighting { path: path.to_vec(), line, kind: hit.kind, fingerprint: fingerprint.clone(), excerpt: excerpt(text, hit.range.start, &hits), example: example_path || hit.example };
            match self.seen.get(&(path.to_vec(), fingerprint.clone())) {
                Some(&at) if latest => {
                    self.all[at] = sighting;
                    added.push(at);
                }
                Some(_) => {}
                None => {
                    self.seen.insert((path.to_vec(), fingerprint), self.all.len());
                    added.push(self.all.len());
                    self.all.push(sighting);
                }
            }
        }
        added
    }

    /// `text` with every value of the run replaced: a name can hold what a file holds.
    pub fn masked(&self, text: &str) -> String {
        self.values.iter().filter(|v| v.len() >= 8).fold(text.to_string(), |t, v| t.replace(v.as_str(), "[secret]"))
    }

    /// The finding of one sighting; `commit` for the history, whose text follows the place.
    pub fn finding(&self, s: &Sighting, commit: Option<&str>, severity: &'static str, title: &'static str, caveat: &'static str, fix: &'static str) -> Found {
        let path = self.masked(&String::from_utf8_lossy(&s.path));
        let at = commit.map(|c| format!(" (commit {c})")).unwrap_or_default();
        let place = format!("{path}:{}{at} [{} #{}]", s.line, s.kind, s.fingerprint);
        let evidence = format!("{path}:{}{at}\n{}", s.line, self.masked(&s.excerpt));
        let raw = [s.path.as_slice(), s.fingerprint.as_bytes()].join(&0);
        Found { severity, title, place, raw, caveat, fix, evidence, asset: "file" }
    }

    /// The repository and each file a sighting names.
    pub fn assets(&self, repo: &str) -> Vec<NewAsset> {
        let mut out = vec![NewAsset { kind: "repo", value: repo.to_string(), raw: None, parent: None, in_scope: true }];
        let paths: BTreeSet<&Vec<u8>> = self.all.iter().map(|s| &s.path).collect();
        out.extend(paths.into_iter().map(|p| NewAsset { kind: "file", value: self.masked(&String::from_utf8_lossy(p)), raw: Some(p.clone()), parent: Some(("repo", repo.to_string())), in_scope: true }));
        out
    }
}
