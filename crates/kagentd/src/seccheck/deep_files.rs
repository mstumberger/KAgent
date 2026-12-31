//! What the model of a deep audit may read of a repository (security-checks.md section 21.3, rules A1, A2 and A6; security work): tracked
//! text files opened through `Beneath` only, without the files of key material, and with every line that holds a secret replaced before
//! the text leaves this file.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;

use kagent_core::fence::defuse_marks;
use kagent_core::safety::hidden_char;
use regex::Regex;

use super::beneath::{self, Beneath};
use super::code::{go_on, hmac, Looked, Skipped};
use super::code_files::secret_name;
use super::code_patterns::{configuration, example, scan};
use crate::import::redact;
use crate::net::guard::clean;

/// More tracked text files than this: refused, nothing is sampled (A6).
pub const TEXT_FILES_MAX: usize = 2000;
pub const TOO_MANY_FILES: &str = "this repository has more than 2,000 text files: a deep audit does not take it";
const TOO_MANY_VALUES: &str = "too many secrets in the files";
/// What stands in the place of a line that holds a secret.
pub const LEFT_OUT: &str = "[KAgent left this line out: it looks like a secret]";
/// The longest path that is offered.
const NAME_MAX: usize = 300;
/// A value shorter than this is in other lines by chance; so is an example word shorter than `EXAMPLE_MIN`.
const VALUE_MIN: usize = 8;
const EXAMPLE_MIN: usize = 16;
const VALUES_MAX: usize = 4000;
/// How far after the header of a private key its material is looked for.
const KEY_LINES: usize = 200;

/// A file that is not readable at all: the code check's notion of key material, and what usually holds nothing but credentials.
pub fn key_material(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    secret_name(path)
        || secret_name(&name)
        || name.starts_with(".env")
        || [".key", ".p8", ".pfx", ".keystore", ".kdbx", ".env"].iter().any(|e| name.ends_with(e))
        || ["id_ecdsa", "id_dsa", ".npmrc", ".pypirc", ".netrc", ".pgpass", ".htpasswd", "credentials", "credentials.json", "credentials.csv", "credentials.yml", "credentials.yaml"].contains(&name.as_str())
}

/// A path that can be shown as it is: nothing in it would be cleaned, redacted or taken for a marker.
fn can_be_shown(path: &str) -> bool {
    path.chars().count() <= NAME_MAX && clean::line(&redact::secrets(path), NAME_MAX) == path && defuse_marks(path) == path
}

/// The text without its hidden characters: one of them inside a key would hide the key from the patterns.
fn plain(text: &str) -> String {
    text.chars().filter(|c| matches!(c, '\n' | '\t') || !hidden_char(*c)).collect()
}

struct Shapes {
    /// A literal given to a name that says it is a secret, whatever its length: stricter than the code check.
    literal: Regex,
    /// The same without quotes, in a configuration file.
    bare: Regex,
    header: Regex,
    material: Regex,
}

fn shapes() -> &'static Shapes {
    static P: OnceLock<Shapes> = OnceLock::new();
    P.get_or_init(|| {
        let re = |p: &str| Regex::new(p).expect("a fixed pattern");
        Shapes {
            literal: re(r#"(?i)[a-z0-9_.\-]*(?:password|passwd|passphrase|pwd|secret|token|api[_\-]?key|private[_\-]?key|db_?pass)[a-z0-9_.\-]*["']?\]?\s*(?::[^=\n"'`]{0,30})?(?:=>|:=|={1,3}|:)\s*[a-z]{0,2}["'`][^"'`\s$<{]{4,}["'`]"#),
            bare: re(r#"(?i)^\s*(?:export\s+|-\s*)?["']?[a-z0-9_.\-]*(?:pass|pwd|secret|token|api[_\-]?key|private[_\-]?key)[a-z0-9_.\-]*["']?\s*[=:]\s*[^\s$<{]{4,}"#),
            header: re("-----BEGIN [A-Z ]*PRIVATE KEY"),
            material: re(r"[A-Za-z0-9+/]{32,}"),
        }
    })
}

/// The lines of `text` (the file `path`, already `plain`) as a model may see them: as many as there are, those with a secret replaced.
fn blanked(text: &str, path: &str, values: &BTreeSet<String>) -> Vec<String> {
    let p = shapes();
    let config = configuration(&path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase());
    let mut hits: Vec<(usize, usize)> = scan(text, path).into_iter().map(|h| (h.range.start, h.range.end)).collect();
    hits.sort_unstable();
    let (mut at, mut next, mut reach, mut after_header) = (0, 0, 0, 0);
    text.split('\n')
        .map(|line| {
            let end = at + line.len();
            while next < hits.len() && hits[next].0 <= end {
                reach = reach.max(hits[next].1);
                next += 1;
            }
            // A hit that ended before this line began does not touch it.
            let touched = reach > at;
            at = end + 1;
            if p.header.is_match(line) {
                after_header = KEY_LINES;
            }
            let key = after_header > 0 && p.material.is_match(line);
            after_header = if line.contains("-----END ") { 0 } else { after_header.saturating_sub(1) };
            let secret = touched || key || p.literal.is_match(line) || (config && p.bare.is_match(line)) || values.iter().any(|v| line.contains(v.as_str()));
            if secret { LEFT_OUT.to_string() } else { line.to_string() }
        })
        .collect()
}

/// One file as it is now.
pub struct Text {
    /// The lines themselves, for their hash only.
    raw: Vec<String>,
    /// The lines as a model may see them.
    pub shown: Vec<String>,
}

impl Text {
    pub fn len(&self) -> usize {
        self.raw.len()
    }

    /// The keyed hash of `count` lines from line `first` (1 is the first); `None` when they are not all there.
    pub fn hash(&self, key: &[u8], first: usize, count: usize) -> Option<String> {
        let from = first.checked_sub(1)?;
        let lines = self.raw.get(from..from.checked_add(count)?).filter(|l| !l.is_empty())?;
        Some(hmac(key, lines.join("\n").as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect())
    }

    /// The first line at which `count` lines have this hash.
    pub fn find(&self, key: &[u8], hash: &str, count: usize) -> Option<usize> {
        (1..=self.len()).find(|first| self.hash(key, *first, count).as_deref() == Some(hash))
    }
}

/// One tracked file for a retest: only its hashes are used, no model is asked.
pub fn one(dir: &Path, path: &str, file_max: u64) -> Result<Text, &'static str> {
    match Beneath::open(dir)?.file(path.as_bytes()).map_or_else(|what| what, |file| beneath::text(file, file_max)) {
        Looked::Text(text) => Ok(Text { raw: plain(&text).split('\n').map(str::to_string).collect(), shown: Vec::new() }),
        _ => Err("the file cannot be read now"),
    }
}

/// The readable files of one repository, held for one run.
pub struct Files {
    folder: Beneath,
    names: BTreeSet<String>,
    values: BTreeSet<String>,
    file_max: u64,
    skipped: Skipped,
    /// Files of key material, and names that cannot be shown.
    held_back: usize,
}

impl std::fmt::Debug for Files {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Files({})", self.names.len())
    }
}

impl Files {
    /// Reads every tracked file once: which are text, and the secret values they hold. `Err` with `TOO_MANY_FILES` over the limit.
    pub fn open(dir: &Path, tracked: &[Vec<u8>], file_max: u64, stop: &AtomicBool) -> Result<Self, &'static str> {
        let mut out = Self { folder: Beneath::open(dir)?, names: BTreeSet::new(), values: BTreeSet::new(), file_max, skipped: Skipped::default(), held_back: 0 };
        for name in tracked {
            go_on(stop)?;
            let text = match out.folder.file(name).map_or_else(|what| what, |file| beneath::text(file, file_max)) {
                Looked::Text(text) => plain(&text),
                Looked::Binary => {
                    out.skipped.binary += 1;
                    continue;
                }
                Looked::Large => {
                    out.skipped.large += 1;
                    continue;
                }
                Looked::NotAFile => {
                    out.skipped.not_files += 1;
                    continue;
                }
                Looked::Gone => {
                    out.skipped.gone += 1;
                    continue;
                }
                Looked::Unreadable => return Err("a tracked file could not be read"),
            };
            out.skipped.read += 1;
            if out.skipped.read > TEXT_FILES_MAX {
                return Err(TOO_MANY_FILES);
            }
            out.remember(&text, &String::from_utf8_lossy(name));
            if out.values.len() > VALUES_MAX {
                return Err(TOO_MANY_VALUES);
            }
            match std::str::from_utf8(name) {
                Ok(path) if !key_material(path) && can_be_shown(path) => {
                    out.names.insert(path.to_string());
                }
                _ => out.held_back += 1,
            }
        }
        // A name can hold what a file holds.
        let (all, values) = (out.names.len(), &out.values);
        out.names.retain(|n| !values.iter().any(|v| n.contains(v.as_str())));
        out.held_back += all - out.names.len();
        Ok(out)
    }

    /// The values found in one file, so the same value is known where it stands with no telling name.
    fn remember(&mut self, text: &str, path: &str) {
        for hit in scan(text, path) {
            let enough = if example(&hit.value) { EXAMPLE_MIN } else { VALUE_MIN };
            if hit.kind == "private key" {
                self.values.extend(text[hit.range].lines().map(str::trim).filter(|l| l.len() >= 32 && !l.starts_with("-----")).map(str::to_string));
            } else if hit.value.len() >= enough {
                self.values.insert(hit.value);
            }
        }
    }

    /// Tracked files a model cannot read.
    pub fn left_out(&self) -> usize {
        let s = &self.skipped;
        self.held_back + s.binary + s.large + s.not_files + s.gone
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }

    /// The file `path` as it is now, without hidden characters. Only a name of the list, exactly as listed, is ever opened.
    fn now(&self, path: &str) -> Result<String, &'static str> {
        if !self.names.contains(path) {
            return Err("no readable file of this repository has this path");
        }
        match self.folder.file(path.as_bytes()).map_or_else(|what| what, |file| beneath::text(file, self.file_max)) {
            Looked::Text(text) => Ok(plain(&text)),
            _ => Err("this file cannot be read now"),
        }
    }

    fn seen(&self, text: &str, path: &str) -> Text {
        Text { shown: blanked(text, path, &self.values), raw: text.split('\n').map(str::to_string).collect() }
    }

    pub fn text(&self, path: &str) -> Result<Text, &'static str> {
        Ok(self.seen(&self.now(path)?, path))
    }

    /// `text` for a search: how many bytes the file has, and its lines when it holds `wanted` (lower case) at all. What a model is
    /// told comes from the lines after the secrets were replaced.
    pub fn holding(&self, path: &str, wanted: &str) -> Option<(usize, Option<Text>)> {
        let text = self.now(path).ok()?;
        Some((text.len(), text.to_lowercase().contains(wanted).then(|| self.seen(&text, path))))
    }

    /// Whether a word of a model holds a value of the repository: it never saw one, so this is a second net.
    pub fn holds_value(&self, text: &str) -> bool {
        self.values.iter().any(|v| text.contains(v.as_str()))
    }
}
