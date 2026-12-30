//! The check `secrets-history` (security-checks.md section 16.3): the same shapes over the lines the history added, read as a stream
//! from git in the sandbox. A history too large or cut short is `failed`, never clean.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;

use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

use super::checks::{Outcome, Report};
use super::code::{self, go_on, CodeEnv};
use super::code_findings::{Judged, Sightings, CAVEAT, CAVEAT_EXAMPLE};
use super::code_tree;
use super::git::{Runner, FAILED};

pub const TITLE: &str = "a key or password was written into the history";
pub const TITLE_CURRENT: &str = "a secret in the history that is also in the current files";
pub const FIX: &str = "Change this key or password where it is used. The history keeps it until then: deleting the file or the line does not take it back.";
const TOO_LARGE: &str = "the history is too large to read (over 200 MB of changes)";
/// The most of one line, and of one run of added lines, that is held.
const LINE_MAX: usize = 1024 * 1024;
/// The longest path (Linux' PATH_MAX): a longer one in the history cannot be a file here.
const PATH_LONGEST: usize = 4096;
/// Bytes of one read, and the reads that wait to be judged.
const CHUNK: usize = 64 * 1024;
const WAITING: usize = 8;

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
    fn flush(&mut self, key: &[u8], stop: &AtomicBool) -> Result<(), &'static str> {
        if let Some(path) = self.path.as_deref().filter(|_| !self.block.is_empty()) {
            // Newest first, so the last one kept is the commit that added it.
            for at in self.seen.add(key, path, &self.block, self.start, true, stop)? {
                self.commits.insert(at, self.commit.clone());
            }
        }
        self.block.clear();
        Ok(())
    }

    fn feed(&mut self, line: &[u8], key: &[u8], stop: &AtomicBool) -> Result<(), &'static str> {
        if let Some(hash) = line.strip_prefix(b"\x01") {
            self.flush(key, stop)?;
            self.commit = String::from_utf8_lossy(&hash[..hash.len().min(12)]).into_owned();
            (self.path, self.columns) = (None, 0);
        } else if line.starts_with(b"diff ") {
            self.flush(key, stop)?;
            (self.path, self.columns) = (None, 0);
        } else if line.starts_with(b"@@") {
            self.flush(key, stop)?;
            let at = line.iter().take_while(|c| **c == b'@').count();
            let new = line[at..].split(|c| *c == b' ').find_map(|w| w.strip_prefix(b"+"));
            let digits: String = new.unwrap_or_default().iter().take_while(|c| c.is_ascii_digit()).map(|c| *c as char).collect();
            (self.columns, self.line) = (at - 1, digits.parse().unwrap_or(0));
        } else if self.columns == 0 {
            if let Some(name) = line.strip_prefix(b"+++ ") {
                if name.len() > 4 * PATH_LONGEST {
                    return Err("a path in the history is too long");
                }
                self.path = unquoted(name).strip_prefix(b"b/").map(<[u8]>::to_vec);
            } else if line.starts_with(b"Binary files ") {
                self.binary += 1;
            }
        } else if line.len() >= self.columns && !line.starts_with(b"\\") {
            let (prefix, text) = line.split_at(self.columns);
            if prefix.contains(&b'-') {
                return Ok(());
            }
            if prefix.iter().all(|c| *c == b'+') {
                if self.block.len() + text.len() > LINE_MAX {
                    self.flush(key, stop)?;
                }
                if self.block.is_empty() {
                    self.start = self.line;
                }
                self.block.push_str(&String::from_utf8_lossy(text));
                self.block.push('\n');
            } else {
                self.flush(key, stop)?;
            }
            self.line += 1;
        }
        Ok(())
    }
}

/// The patch text on its blocking thread: the chunks of the channel, fed line by line.
#[derive(Default)]
struct Lines {
    patch: Patch,
    line: Vec<u8>,
    /// Long lines that were cut, and whether the one being read is.
    cut: usize,
    over: bool,
}

impl Lines {
    fn chunk(&mut self, chunk: &[u8], key: &[u8], stop: &AtomicBool) -> Result<(), &'static str> {
        for (i, part) in chunk.split(|b| *b == b'\n').enumerate() {
            if i > 0 {
                go_on(stop)?;
                self.patch.feed(&self.line, key, stop)?;
                self.line.clear();
                self.over = false;
            }
            let room = LINE_MAX - self.line.len();
            if part.len() > room && !self.over {
                (self.cut, self.over) = (self.cut + 1, true);
            }
            self.line.extend_from_slice(&part[..part.len().min(room)]);
        }
        Ok(())
    }

    /// Everything the channel gives until git's side is closed.
    fn all(mut self, mut chunks: mpsc::Receiver<Vec<u8>>, key: &[u8], stop: &AtomicBool) -> Result<Self, &'static str> {
        while let Some(chunk) = chunks.blocking_recv() {
            self.chunk(&chunk, key, stop)?;
        }
        go_on(stop)?;
        let line = std::mem::take(&mut self.line);
        self.patch.feed(&line, key, stop)?;
        self.patch.flush(key, stop)?;
        Ok(self)
    }
}

/// Git's output into the channel, within the limit and to its good end. It also ends when nobody reads any more: the other side then says why.
async fn pour(dir: &Path, env: &CodeEnv, git: &Runner, chunks: mpsc::Sender<Vec<u8>>) -> Result<(), &'static str> {
    let mut child = git.start(dir, "log", &LOG)?;
    let mut out = child.stdout.take().ok_or(FAILED)?;
    let mut total = 0u64;
    loop {
        let mut chunk = vec![0u8; CHUNK];
        let n = out.read(&mut chunk).await.map_err(|_| FAILED)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > env.limits.patch {
            return Err(TOO_LARGE);
        }
        chunk.truncate(n);
        if chunks.send(chunk).await.is_err() {
            return Ok(());
        }
    }
    match child.wait().await.map_err(|_| FAILED)?.success() {
        true => Ok(()),
        false => Err("git could not read the history"),
    }
}

/// The patch of the whole history. The reading waits for git here, the judging is on a blocking thread: the time limit and Stop reach
/// both, and at most `WAITING` chunks lie between them.
async fn read(dir: &Path, env: &CodeEnv, key: [u8; 32], git: &Runner) -> Result<Lines, Outcome> {
    let (sender, chunks) = mpsc::channel(WAITING);
    let (poured, judged) = tokio::join!(pour(dir, env, git, sender), code::blocking(move |stop| Lines::default().all(chunks, &key, stop)));
    // What git failed at comes first: the other side then saw a history cut short.
    poured.map_err(Runner::ended)?;
    judged
}

pub async fn history(dir: &Path, env: &CodeEnv) -> Report {
    let key = match env.fingerprint_key() {
        Ok(key) => key,
        Err(outcome) => return Report::ended(outcome),
    };
    let git = match Runner::boxed(env).await {
        Ok(g) => g,
        Err(outcome) => return Report::ended(outcome),
    };
    let fail = |why: &str| Report::ended(Outcome::Failed(why.into()));
    let git = match git.output(dir, "rev-parse", &["--is-shallow-repository", "--show-object-format"]).await {
        Ok((true, out)) if out == b"false\nsha1\n" => git,
        Ok((true, out)) if out == b"false\nsha256\n" => git.sha256(),
        Ok((true, out)) if out.starts_with(b"false") => return fail("the names of its objects are of an unknown kind"),
        Ok((true, _)) => return fail("the clone is shallow: its history is not all here"),
        Ok(_) => return fail(FAILED),
        Err(why) => return Report::ended(Runner::ended(why)),
    };
    // What the files hold now is the finding of `secrets`. When they cannot be judged, nothing counts as current.
    let current = code_tree::fingerprints(dir, env).await.unwrap_or_default();
    let read = match read(dir, env, key, &git).await {
        Ok(read) => read,
        Err(outcome) => return Report::ended(outcome),
    };
    let repo = dir.to_string_lossy().into_owned();
    code::blocking(move |stop| judged(&repo, &read, &current, stop)).await.unwrap_or_else(Report::ended)
}

fn judged(repo: &str, read: &Lines, current: &HashSet<String>, stop: &AtomicBool) -> Result<Report, &'static str> {
    let patch = &read.patch;
    let mut notes = vec![format!("history read; {} values also in the current files", patch.seen.all.iter().filter(|s| current.contains(&s.fingerprint)).count())];
    if patch.binary > 0 {
        notes.push(format!("{} binary changes not read", patch.binary));
    }
    if read.cut > 0 {
        notes.push(format!("{} long lines cut", read.cut));
    }
    patch.seen.report(repo, notes.join("; "), FIX, stop, |at, s| {
        let (severity, title, caveat) = match () {
            _ if current.contains(&s.fingerprint) => ("info", TITLE_CURRENT, CAVEAT),
            _ if s.example => ("low", TITLE, CAVEAT_EXAMPLE),
            _ => ("high", TITLE, CAVEAT),
        };
        Judged { commit: patch.commits.get(&at).map(String::as_str), severity, title, caveat }
    })
}
