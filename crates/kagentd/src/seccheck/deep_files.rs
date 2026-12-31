//! What the model of a deep audit may read of a repository (security-checks.md section 21.3, rules A1, A2 and A6; security work): tracked
//! text files opened through `Beneath` only, without the files of key material, and with every line that holds a secret replaced before
//! the text leaves this file.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use kagent_core::fence::defuse_marks;
use kagent_core::safety::hidden_char;

use super::beneath::{self, Beneath};
use super::code::{go_on, hmac, Looked, Skipped};
use super::deep_secrets::{self, key_material, LEFT_OUT};
use crate::import::redact;
use crate::net::guard::clean;

/// More tracked text files than this: refused, nothing is sampled (A6).
pub const TEXT_FILES_MAX: usize = 2000;
pub const TOO_MANY_FILES: &str = "this repository has more than 2,000 text files: a deep audit does not take it";
const TOO_MANY_VALUES: &str = "too many secrets in the files";
/// The longest path that is offered.
const NAME_MAX: usize = 300;
const VALUES_MAX: usize = 4000;

/// A path that can be shown as it is: nothing in it would be cleaned, redacted or taken for a marker.
fn can_be_shown(path: &str) -> bool {
    path.chars().count() <= NAME_MAX && clean::line(&redact::secrets(path), NAME_MAX) == path && defuse_marks(path) == path
}

/// The text without its hidden characters: one of them inside a key would hide the key from the patterns.
fn plain(text: &str) -> String {
    text.chars().filter(|c| matches!(c, '\n' | '\t') || !hidden_char(*c)).collect()
}

/// One file as it is now.
pub struct Text {
    /// The lines themselves, for their hash only.
    raw: Vec<String>,
    /// The lines as a model may see them.
    pub shown: Vec<String>,
    /// How many of them were replaced.
    left_out: usize,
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

    /// Whether these lines hold a letter or a digit: a weakness is not in an empty line or a bracket.
    pub fn says_something(&self, first: usize, count: usize) -> bool {
        self.raw.iter().skip(first.saturating_sub(1)).take(count).any(|l| l.chars().any(char::is_alphanumeric))
    }

    /// The first line at which `count` lines have this hash.
    pub fn find(&self, key: &[u8], hash: &str, count: usize) -> Option<usize> {
        (1..=self.len()).find(|first| self.hash(key, *first, count).as_deref() == Some(hash))
    }
}

/// One tracked file for a retest: only its hashes are used, no model is asked.
pub fn one(dir: &Path, path: &str, file_max: u64) -> Result<Text, &'static str> {
    match Beneath::open(dir)?.file(path.as_bytes()).map_or_else(|what| what, |file| beneath::text(file, file_max)) {
        Looked::Text(text) => Ok(Text { raw: plain(&text).split('\n').map(str::to_string).collect(), shown: Vec::new(), left_out: 0 }),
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
    /// Text files of key material, and names that cannot be shown.
    keys: usize,
    unnamed: usize,
    /// Lines left out as secrets, and in how many readable files, as they were when the run began.
    lines: usize,
    lines_in: usize,
}

impl std::fmt::Debug for Files {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Files({})", self.names.len())
    }
}

impl Files {
    /// Reads every tracked file once: which are text, and the secret values they hold. `Err` with `TOO_MANY_FILES` over the limit.
    pub fn open(dir: &Path, tracked: &[Vec<u8>], file_max: u64, stop: &AtomicBool) -> Result<Self, &'static str> {
        let mut out = Self { folder: Beneath::open(dir)?, names: BTreeSet::new(), values: BTreeSet::new(), file_max, skipped: Skipped::default(), keys: 0, unnamed: 0, lines: 0, lines_in: 0 };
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
            deep_secrets::values(&text, &String::from_utf8_lossy(name), &mut out.values);
            if out.values.len() > VALUES_MAX {
                return Err(TOO_MANY_VALUES);
            }
            match std::str::from_utf8(name) {
                Ok(path) if !key_material(path) && can_be_shown(path) => {
                    out.names.insert(path.to_string());
                }
                Ok(path) if key_material(path) => out.keys += 1,
                _ => out.unnamed += 1,
            }
        }
        // A name can hold what a file holds.
        let (all, values) = (out.names.len(), &out.values);
        out.names.retain(|n| !values.iter().any(|v| n.contains(v.as_str())));
        out.unnamed += all - out.names.len();
        // Only now every value is known.
        for name in &out.names {
            go_on(stop)?;
            let gone = out.text(name).map_or(0, |t| t.left_out);
            out.lines += gone;
            out.lines_in += usize::from(gone > 0);
        }
        Ok(out)
    }

    /// What a model cannot read, for the note of the run: counts only, no path.
    pub fn told(&self) -> Vec<String> {
        let s = &self.skipped;
        let mut out = vec![format!("{} readable files", self.names.len()), format!("{} lines left out as secrets in {} files", self.lines, self.lines_in)];
        let more = [(self.keys, "files of key material not read"), (s.binary, "binary files not read"), (s.large + s.not_files + s.gone, "files not read: too large, a link or gone"), (self.unnamed, "files not read: a name that cannot be shown")];
        out.extend(more.iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")));
        out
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
        let lines = deep_secrets::without_secrets(text, path, &self.values);
        Text { left_out: lines.iter().filter(|l| l.is_none()).count(), shown: lines.into_iter().map(|l| l.unwrap_or(LEFT_OUT).to_string()).collect(), raw: text.split('\n').map(str::to_string).collect() }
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
