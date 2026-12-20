//! The owner's code as a source (training.md section 18.3, security work). A folder is checked (it exists, it is no protected place, it
//! is the top of a git repository), its tracked files are listed through the one hardened way of starting git, and every file that could
//! carry a secret is left out whole and counted: by its name, because git ignores it, a link, its size, binary content, or a secret in it.
//! What is left is cut into excerpts. File content is data: nothing here reads it as anything but text to show the teacher.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::SeedableRng;
use serde::{Deserialize, Serialize};

/// At most this many excerpts per folder, and characters per excerpt.
pub const MAX_EXCERPTS: usize = 200;
pub const MAX_EXCERPT_CHARS: usize = 6_000;

/// The files left out, by reason.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LeftOut {
    pub name: u32,
    pub ignored: u32,
    pub link: u32,
    pub unreadable: u32,
    pub size: u32,
    pub binary: u32,
    pub secret: u32,
}

impl LeftOut {
    /// The counts that are not zero, as `name 3, secret 1`; `none` when every count is zero.
    pub fn named(&self) -> String {
        let all = [("name", self.name), ("ignored", self.ignored), ("link", self.link), ("unreadable", self.unreadable), ("size", self.size), ("binary", self.binary), ("secret", self.secret)];
        let parts: Vec<String> = all.iter().filter(|(_, n)| *n > 0).map(|(k, n)| format!("{k} {n}")).collect();
        if parts.is_empty() {
            "none".into()
        } else {
            parts.join(", ")
        }
    }
}

/// One excerpt, a line of `code.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Excerpt {
    pub n: u32,
    pub folder: String,
    pub path: String,
    pub text: String,
}

/// What a folder gives.
#[derive(Debug, Clone)]
pub struct Scan {
    /// The canonical folder.
    pub folder: PathBuf,
    /// The tracked `.rs` files.
    pub tracked: u32,
    /// The relative paths of the files that will be used (at most `MAX_EXCERPTS`), sorted.
    pub files: Vec<String>,
    /// The files that passed the name and ignore checks but were not read: `MAX_EXCERPTS` usable files were found before them.
    pub not_read: u32,
    pub left_out: LeftOut,
    /// At most `MAX_EXCERPTS`, shuffled by the seed.
    pub excerpts: Vec<Excerpt>,
}

/// The checks of a folder (the preview and Start): its canonical path, or the refusal.
pub fn check_folder(folder: &str) -> Result<PathBuf, String> {
    let raw = Path::new(folder);
    if !raw.is_absolute() || !std::fs::metadata(raw).is_ok_and(|m| m.is_dir()) {
        return Err(format!("the folder {folder} does not exist or is not a folder"));
    }
    let canonical = std::fs::canonicalize(raw).map_err(|_| format!("the folder {folder} does not exist or is not a folder"))?;
    if protected(raw) || protected(&canonical) {
        return Err(format!("the folder {folder} is a protected place (KAgent's own data, credentials, keys): it is never a source"));
    }
    let has_git = std::fs::symlink_metadata(canonical.join(".git")).is_ok();
    if !has_git || kagent_core::gitsafe::gitdir_problem(&canonical).is_some() {
        return Err(format!("the folder {folder} is not the top of a git repository: only files git tracks are read"));
    }
    Ok(canonical)
}

/// A protected place (KAgent's own config and data, credentials, root's files), or a folder inside one or holding one (training.md
/// section 18.3): a folder of the owner's code or a dataset is none of them.
pub fn protected(path: &Path) -> bool {
    kagent_core::allowlist::sensitive(path) || kagent_core::allowlist::holds_sensitive(path)
}

/// Whether a tracked path is left out by its name: a control character, a key or secret file's name, a credentials folder.
pub fn name_denied(rel: &str) -> bool {
    if rel.chars().any(char::is_control) {
        return true;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.iter().any(|p| matches!(*p, ".ssh" | ".gnupg" | ".aws" | ".password-store" | "keyrings" | ".kube" | ".docker" | ".codex" | ".netrc" | ".git-credentials")) {
        return true;
    }
    let base = parts.last().copied().unwrap_or("").to_lowercase();
    let starts = [".env", "id_rsa", "id_ed25519", "id_ecdsa"];
    let ends = [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".gpg", ".kdbx", ".tfstate"];
    let holds = ["secret", "credential", "token"];
    starts.iter().any(|s| base.starts_with(s)) || ends.iter().any(|e| base.ends_with(e)) || holds.iter().any(|h| base.contains(h))
}

/// The output of a git call in the folder, or why it failed. `input`: what git reads on its standard input (nothing when empty);
/// `ok_codes`: the exit codes that are an answer.
fn git(folder: &Path, sub: &str, args: &[&str], input: Vec<u8>, ok_codes: &[i32]) -> Result<Vec<u8>, String> {
    let mut cmd = kagent_core::gitsafe::command(folder, sub, args)?;
    let stdin = if input.is_empty() { Stdio::null() } else { Stdio::piped() };
    let mut child = cmd.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("git did not start ({e})"))?;
    // Written from its own thread, so a git that answers while it reads never waits on a full pipe.
    let writer = child.stdin.take().map(|mut w| std::thread::spawn(move || std::io::Write::write_all(&mut w, &input)));
    let out = child.wait_with_output().map_err(|e| format!("git did not finish ({e})"))?;
    if let Some(Ok(Err(e))) = writer.map(std::thread::JoinHandle::join) {
        return Err(format!("git {sub} did not read its input ({e})"));
    }
    match out.status.code() {
        Some(c) if ok_codes.contains(&c) => Ok(out.stdout),
        Some(c) => Err(format!("git {sub} ended with {c}")),
        None => Err(format!("git {sub} was stopped")),
    }
}

/// NUL separated names.
fn split_z(bytes: &[u8]) -> Vec<Vec<u8>> {
    bytes.split(|b| *b == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect()
}

/// Which of `names` git ignores in the folder, the index aside (a file tracked before it was ignored is reported too). A failure of git
/// fails the scan: nothing is read that git was not asked about.
fn ignored(folder: &Path, names: &[String]) -> Result<std::collections::HashSet<String>, String> {
    if names.is_empty() {
        return Ok(Default::default());
    }
    // The names go on standard input, NUL separated (`-z` needs `--stdin`), so no name is quoted and none can be read as an option.
    let input: Vec<u8> = names.iter().flat_map(|n| n.bytes().chain([0])).collect();
    let bytes = git(folder, "check-ignore", &["--stdin", "-z", "--no-index"], input, &[0, 1])?;
    Ok(split_z(&bytes).into_iter().filter_map(|n| String::from_utf8(n).ok()).collect())
}

/// The text of a file that can be used, or the reason it is left out.
fn read_one(root: &Path, rel: &str, max_bytes: u64) -> Result<String, &'static str> {
    let path = root.join(rel);
    let meta = std::fs::symlink_metadata(&path).map_err(|_| "unreadable")?;
    if meta.file_type().is_symlink() {
        return Err("link");
    }
    if !meta.is_file() {
        return Err("unreadable");
    }
    let real = std::fs::canonicalize(&path).map_err(|_| "unreadable")?;
    if !real.starts_with(root) {
        return Err("link");
    }
    if meta.len() > max_bytes {
        return Err("size");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&real).and_then(|f| f.take(max_bytes + 1).read_to_end(&mut bytes)).map_err(|_| "unreadable")?;
    if bytes.len() as u64 > max_bytes {
        return Err("size");
    }
    if bytes.contains(&0) {
        return Err("binary");
    }
    let text = String::from_utf8(bytes).map_err(|_| "binary")?;
    if kagent_core::secrets::find_secret(&text).is_some() {
        return Err("secret");
    }
    Ok(text)
}

/// `text` cut at a line boundary to at most `max` characters (a first line longer than that is cut where it reaches it).
pub fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        if out.chars().count() + line.chars().count() > max {
            break;
        }
        out.push_str(line);
    }
    if out.is_empty() {
        out = text.chars().take(max).collect();
    }
    out
}

/// List, screen and cut the folder's code. `max_kb` is `settings.training.maxFileKb`; `seed` the run's.
pub fn scan(folder: &str, max_kb: u32, seed: u64) -> Result<Scan, String> {
    let root = check_folder(folder)?;
    let listing = git(&root, "ls-files", &["-z"], Vec::new(), &[0]).map_err(|e| format!("git could not list the files of {folder} ({e})"))?;
    let mut left = LeftOut::default();
    let mut rs = Vec::new();
    for raw in split_z(&listing) {
        let Ok(rel) = String::from_utf8(raw) else {
            left.name += 1;
            continue;
        };
        if name_denied(&rel) {
            left.name += 1;
            continue;
        }
        if rel.ends_with(".rs") {
            rs.push(rel);
        }
    }
    let tracked = rs.len() as u32;
    let skip = ignored(&root, &rs).map_err(|e| format!("git could not list the files of {folder} ({e})"))?;
    let max_bytes = u64::from(max_kb) * 1024;
    let mut order: Vec<String> = Vec::new();
    for rel in rs {
        if skip.contains(&rel) {
            left.ignored += 1;
        } else {
            order.push(rel);
        }
    }
    // Chosen by name first (the run's seed), then read in that order until enough are usable: a refused file is replaced by the next, and
    // only the cut excerpt of a usable one is kept (training.md section 18.3).
    order.shuffle(&mut StdRng::seed_from_u64(seed ^ 0x434f_4445));
    let mut usable: Vec<(String, String)> = Vec::new();
    let mut rest = order.into_iter();
    for rel in rest.by_ref() {
        if kagent_core::secrets::find_secret(&rel).is_some() {
            left.secret += 1;
            continue;
        }
        match read_one(&root, &rel, max_bytes) {
            Ok(text) => {
                usable.push((rel, cut(&text, MAX_EXCERPT_CHARS)));
                if usable.len() >= MAX_EXCERPTS {
                    break;
                }
            }
            Err("link") => left.link += 1,
            Err("size") => left.size += 1,
            Err("binary") => left.binary += 1,
            Err("secret") => left.secret += 1,
            Err(_) => left.unreadable += 1,
        }
    }
    if usable.is_empty() {
        return Err(format!("no file of {folder} can be used: {tracked} tracked .rs files, all left out ({})", left.named()));
    }
    let not_read = rest.count() as u32;
    let mut files: Vec<String> = usable.iter().map(|(r, _)| r.clone()).collect();
    files.sort();
    let shown = root.display().to_string();
    let excerpts = usable.into_iter().zip(0u32..).map(|((path, text), n)| Excerpt { n, folder: shown.clone(), path, text }).collect();
    Ok(Scan { folder: root, tracked, files, not_read, left_out: left, excerpts })
}
