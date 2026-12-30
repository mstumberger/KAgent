//! The check `secrets-history` (security-checks.md section 16.3): the same shapes over the lines the history added, read as a stream
//! from git in the sandbox. A history too large or cut short is `failed`, never clean.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use tokio::io::AsyncReadExt;

use super::checks::{Outcome, Report, FINDINGS_MAX};
use super::code::CodeEnv;
use super::code_findings::{Sightings, CAVEAT, CAVEAT_EXAMPLE};
use super::code_tree;
use super::git::{Runner, FAILED};

pub const TITLE: &str = "a key or password was written into the history";
pub const TITLE_CURRENT: &str = "a secret in the history that is also in the current files";
pub const FIX: &str = "Change this key or password where it is used. The history keeps it until then: deleting the file or the line does not take it back.";
const TOO_LARGE: &str = "the history is too large to read (over 200 MB of changes)";
/// The most of one line, and of one run of added lines, that is held.
const LINE_MAX: usize = 1024 * 1024;

/// Every argument of the log: constants. Added lines only are judged; in a merge only those neither side had.
const LOG: [&str; 13] = ["--all", "--root", "--no-color", "--no-renames", "--no-decorate", "--no-notes", "--unified=0", "--inter-hunk-context=0", "--diff-merges=dense-combined", "--src-prefix=a/", "--dst-prefix=b/", "-O/dev/null", "--format=%x01%H"];

/// A name as git quotes it in a patch header (`"a\tb\001"`), back as bytes.
pub fn unquoted(name: &[u8]) -> Vec<u8> {
    if name.first() != Some(&b'"') {
        return name.strip_suffix(b"\t").unwrap_or(name).to_vec();
    }
    let mut out = Vec::new();
    let mut rest = name[1..].iter().copied();
    while let Some(c) = rest.next() {
        match c {
            b'"' => break,
            b'\\' => match rest.next() {
                Some(d @ b'0'..=b'7') => {
                    let digit = |x: Option<u8>| u32::from(x.unwrap_or(b'0').wrapping_sub(b'0'));
                    let n = digit(Some(d)) * 64 + digit(rest.next()) * 8 + digit(rest.next());
                    out.push(n as u8);
                }
                Some(e) => out.push(match e {
                    b'a' => 7,
                    b'b' => 8,
                    b't' => b'\t',
                    b'n' => b'\n',
                    b'v' => 11,
                    b'f' => 12,
                    b'r' => b'\r',
                    other => other,
                }),
                None => break,
            },
            other => out.push(other),
        }
    }
    out
}

/// What the patch text has told so far.
#[derive(Default)]
struct Patch {
    commit: String,
    path: Option<Vec<u8>>,
    /// Prefix columns of the hunk; 0 outside one.
    columns: usize,
    line: usize,
    /// A run of added lines and the number of its first.
    block: String,
    start: usize,
    binary: usize,
    seen: Sightings,
    /// The commit of each sighting.
    commits: HashMap<usize, String>,
}

impl Patch {
    fn flush(&mut self, key: &[u8]) {
        if let Some(path) = self.path.as_deref().filter(|_| !self.block.is_empty()) {
            // Newest first, so the last one kept is the commit that added it.
            for at in self.seen.add(key, path, &self.block, self.start, true) {
                self.commits.insert(at, self.commit.clone());
            }
        }
        self.block.clear();
    }

    fn feed(&mut self, line: &[u8], key: &[u8]) {
        if let Some(hash) = line.strip_prefix(b"\x01") {
            self.flush(key);
            self.commit = String::from_utf8_lossy(&hash[..hash.len().min(12)]).into_owned();
            (self.path, self.columns) = (None, 0);
        } else if line.starts_with(b"diff ") {
            self.flush(key);
            (self.path, self.columns) = (None, 0);
        } else if line.starts_with(b"@@") {
            self.flush(key);
            let at = line.iter().take_while(|c| **c == b'@').count();
            let new = line[at..].split(|c| *c == b' ').find_map(|w| w.strip_prefix(b"+"));
            let digits: String = new.unwrap_or_default().iter().take_while(|c| c.is_ascii_digit()).map(|c| *c as char).collect();
            (self.columns, self.line) = (at - 1, digits.parse().unwrap_or(0));
        } else if self.columns == 0 {
            if let Some(name) = line.strip_prefix(b"+++ ") {
                self.path = unquoted(name).strip_prefix(b"b/").map(<[u8]>::to_vec);
            } else if line.starts_with(b"Binary files ") {
                self.binary += 1;
            }
        } else if line.len() >= self.columns && !line.starts_with(b"\\") {
            let (prefix, text) = line.split_at(self.columns);
            if prefix.contains(&b'-') {
                return;
            }
            if prefix.iter().all(|c| *c == b'+') {
                if self.block.len() + text.len() > LINE_MAX {
                    self.flush(key);
                }
                if self.block.is_empty() {
                    self.start = self.line;
                }
                self.block.push_str(&String::from_utf8_lossy(text));
                self.block.push('\n');
            } else {
                self.flush(key);
            }
            self.line += 1;
        }
    }
}

/// The patch of the whole history, fed line by line; the number of long lines that were cut.
async fn read(dir: &Path, env: &CodeEnv, git: &Runner, patch: &mut Patch) -> Result<usize, &'static str> {
    let mut child = git.start(dir, "log", &LOG)?;
    let mut out = child.stdout.take().ok_or(FAILED)?;
    let (mut chunk, mut line, mut total, mut cut, mut over) = (vec![0u8; 64 * 1024], Vec::new(), 0u64, 0, false);
    loop {
        let n = out.read(&mut chunk).await.map_err(|_| FAILED)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > env.limits.patch {
            return Err(TOO_LARGE);
        }
        for (i, part) in chunk[..n].split(|b| *b == b'\n').enumerate() {
            if i > 0 {
                patch.feed(&line, &env.key);
                line.clear();
                over = false;
            }
            let room = LINE_MAX - line.len();
            if part.len() > room && !over {
                (cut, over) = (cut + 1, true);
            }
            line.extend_from_slice(&part[..part.len().min(room)]);
        }
        if patch.seen.all.len() > FINDINGS_MAX {
            return Err("too many findings");
        }
        tokio::task::yield_now().await;
    }
    patch.feed(&line, &env.key);
    patch.flush(&env.key);
    if !child.wait().await.map_err(|_| FAILED)?.success() {
        return Err("git could not read the history");
    }
    Ok(cut)
}

pub async fn history(dir: &Path, env: &CodeEnv) -> Report {
    let git = match Runner::boxed(env).await {
        Ok(g) => g,
        Err(outcome) => return Report::ended(outcome),
    };
    let fail = |why: &str| Report::ended(Outcome::Failed(why.into()));
    match git.output(dir, "rev-parse", &["--is-shallow-repository"]).await {
        Ok((true, out)) if out.starts_with(b"false") => {}
        Ok((true, _)) => return fail("the clone is shallow: its history is not all here"),
        Ok(_) => return fail(FAILED),
        Err(why) => return fail(why),
    }
    // What the files hold now is the finding of `secrets`. When they cannot be judged, nothing counts as current.
    let current: HashSet<String> = code_tree::sightings(dir, env).await.map(|(s, _)| s.all.into_iter().map(|s| s.fingerprint).collect()).unwrap_or_default();
    let mut patch = Patch::default();
    let cut = match read(dir, env, &git, &mut patch).await {
        Ok(cut) => cut,
        Err(why) => return fail(why),
    };
    if patch.seen.all.len() > FINDINGS_MAX {
        return fail("too many findings");
    }
    let mut report = Report::ended(Outcome::Ran);
    let mut notes = vec![format!("history read; {} values also in the current files", patch.seen.all.iter().filter(|s| current.contains(&s.fingerprint)).count())];
    if patch.binary > 0 {
        notes.push(format!("{} binary changes not read", patch.binary));
    }
    if cut > 0 {
        notes.push(format!("{cut} long lines cut"));
    }
    report.note = Some(notes.join("; "));
    report.assets = patch.seen.assets(&dir.to_string_lossy());
    report.found = patch
        .seen
        .all
        .iter()
        .enumerate()
        .map(|(at, s)| {
            let (severity, title, caveat) = match () {
                _ if current.contains(&s.fingerprint) => ("info", TITLE_CURRENT, CAVEAT),
                _ if s.example => ("low", TITLE, CAVEAT_EXAMPLE),
                _ => ("high", TITLE, CAVEAT),
            };
            patch.seen.finding(s, patch.commits.get(&at).map(String::as_str), severity, title, caveat, FIX)
        })
        .collect();
    report
}
