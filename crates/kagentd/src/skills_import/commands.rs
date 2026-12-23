//! Claude Code's commands as skills (import.md section 9): `commands/**/*.md` of the user and of the projects named in `~/.claude.json`.
//! A file is read as DATA: a line that runs a command (`!`) and a file reference (`@`) are neither run nor read, the tool permissions
//! of its frontmatter are dropped (and listed), and the skill that is written is switched off by the caller before the first file.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::import::redact;
use crate::skills_sources::ImportRecord;
use super::{copy, taken, Installed, ImportOutcome, Skipped, NAME_EXISTS};

const MAX_FILE: u64 = 100 * 1024;
const MAX_FILES: usize = 200;
const MAX_FOLDERS: usize = 50;
const MAX_DEPTH: usize = 3;
const MAX_PER_FOLDER: usize = 500;
const MAX_LISTED: usize = 20;
const MAX_SHOWN: usize = 200;
const MAX_CLAUDE_JSON: u64 = 8 * 1024 * 1024;
use kagent_core::platform::open_flags::O_NOFOLLOW;

/// One command found, converted. Nothing of it has been run or read beyond the file itself.
#[derive(Debug, Clone)]
pub struct Command {
    pub key: String,
    pub name: String,
    pub place: String,
    pub path: PathBuf,
    pub description: String,
    /// The body as it will be stored (`$ARGUMENTS` mapped, a note on top when something was not run).
    pub body: String,
    /// `!` lines, `@` references: shown as text.
    pub runs: Vec<String>,
    pub refs: Vec<String>,
    /// `none`, `mapped` (`$ARGUMENTS`) or `positional` (`$1`...: not supported).
    pub args: &'static str,
    /// Frontmatter keys KAgent has no field for, with their values as text.
    pub ignored: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileNote {
    pub path: String,
    pub entries: usize,
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<FileNote>,
    pub commands: Vec<Command>,
}

fn cut(text: &str, max: usize) -> String {
    let t: String = text.chars().take(max).collect();
    if text.chars().count() > max { format!("{t}...") } else { t }
}

/// The name of a skill from the path of a command: folders are a prefix.
fn skill_name(rel: &str) -> Option<String> {
    let stem = rel.strip_suffix(".md")?;
    let mut out = String::new();
    for c in stem.to_ascii_lowercase().chars() {
        let c = if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '-' };
        if c == '-' && (out.is_empty() || out.ends_with('-')) {
            continue;
        }
        out.push(c);
    }
    out.truncate(64);
    let out = out.trim_end_matches('-').to_string();
    kagent_core::skills::frontmatter::valid_name(&out).then_some(out)
}

/// `(frontmatter pairs, body)`. A key's value runs over its indented lines (a list of tools).
pub(crate) fn split(raw: &str) -> (Vec<(String, String)>, &str) {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut lines = raw.split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some("---") {
        return (Vec::new(), raw);
    }
    let mut used = raw.find('\n').map_or(raw.len(), |i| i + 1);
    let mut pairs: Vec<(String, String)> = Vec::new();
    for line in lines {
        used += line.len();
        let t = line.trim_end();
        if t == "---" {
            return (pairs, &raw[used..]);
        }
        if t.starts_with([' ', '\t', '-']) {
            if let Some((_, v)) = pairs.last_mut() {
                let more = t.trim_start_matches([' ', '\t', '-']).trim();
                if !more.is_empty() {
                    if !v.is_empty() {
                        v.push_str(", ");
                    }
                    v.push_str(more);
                }
            }
        } else if let Some((k, v)) = t.split_once(':') {
            if !k.trim().is_empty() && !k.starts_with('#') {
                pairs.push((k.trim().to_string(), v.trim().trim_matches(['"', '\'']).to_string()));
            }
        }
    }
    // No closing fence: it was no frontmatter.
    (Vec::new(), raw)
}

/// The commands of `` !`cmd` `` and of a line that starts with `!`; the `@path` words.
pub(crate) fn find_text_that_would_act(body: &str) -> (Vec<String>, Vec<String>) {
    let (mut runs, mut refs) = (Vec::new(), Vec::new());
    for line in body.lines() {
        let t = line.trim_start();
        if t.starts_with('!') && !t.starts_with("![") {
            runs.push(cut(t, MAX_SHOWN));
        }
        let mut rest = line;
        while let Some(i) = rest.find("!`") {
            let after = &rest[i + 2..];
            let Some(end) = after.find('`') else { break };
            if !t.starts_with('!') {
                runs.push(cut(&after[..end], MAX_SHOWN));
            }
            rest = &after[end + 1..];
        }
        let bytes = line.as_bytes();
        for (i, _) in line.match_indices('@') {
            let before_ok = i == 0 || bytes[i - 1].is_ascii_whitespace() || matches!(bytes[i - 1], b'(' | b'"' | b'\'' | b'`');
            let word: String = line[i + 1..].chars().take_while(|c| !c.is_whitespace() && !matches!(c, ')' | '"' | '\'' | '`' | ',')).collect();
            if before_ok && word.chars().next().is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '~' | '/' | '_')) {
                refs.push(cut(&format!("@{word}"), MAX_SHOWN));
            }
        }
    }
    runs.truncate(MAX_LISTED);
    refs.truncate(MAX_LISTED);
    (runs, refs)
}

fn positional(body: &str) -> bool {
    let b = body.as_bytes();
    b.windows(2).any(|w| w[0] == b'$' && (b'1'..=b'9').contains(&w[1]))
}

fn convert(key: String, rel: &str, place: String, path: PathBuf, raw: &str) -> Result<Command, String> {
    let name = skill_name(rel).ok_or_else(|| "a skill name cannot be made from the file name".to_string())?;
    // A secret that a file holds is in neither the skill nor the card.
    let raw = redact::secrets(raw);
    let (pairs, body) = split(&raw);
    let mut description = String::new();
    let mut ignored = Vec::new();
    for (k, v) in pairs {
        if k == "description" {
            description = v;
        } else {
            ignored.push((cut(&k, 60), cut(&v, MAX_SHOWN)));
        }
    }
    if description.trim().is_empty() {
        description = body.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).map(|l| cut(l, 140)).unwrap_or_default();
    }
    let (runs, refs) = find_text_that_would_act(body);
    let args = if positional(body) { "positional" } else if body.contains("$ARGUMENTS") { "mapped" } else { "none" };
    let mut text = body.replace("$ARGUMENTS", &format!("the request that follows /{name} in the message"));
    if !runs.is_empty() || !refs.is_empty() {
        text = format!("> Imported from a Claude Code command. The lines that start with ! and the `!`...`` parts were NOT run and the @ references were NOT read: they are text.\n\n{text}");
    }
    Ok(Command { key, name, place, path, description, body: text, runs, refs, args, ignored })
}

/// Read one command file: a regular file (never a link), at most [`MAX_FILE`].
fn read_command(path: &Path) -> Result<String, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("cannot be read ({})", e.kind()))?;
    if meta.file_type().is_symlink() {
        return Err("is a link: not followed".into());
    }
    if !meta.is_file() {
        return Err("is not a regular file".into());
    }
    if meta.len() > MAX_FILE {
        return Err("is over 100 KB: skipped".into());
    }
    let file = std::fs::OpenOptions::new().read(true).custom_flags(O_NOFOLLOW).open(path).map_err(|e| format!("cannot be read ({})", e.kind()))?;
    let mut text = String::new();
    file.take(MAX_FILE).read_to_string(&mut text).map_err(|_| "is not text".to_string())?;
    Ok(text)
}

/// The files of one `commands` folder, as paths relative to it, in a stable order.
fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<String>, notes: &mut Vec<FileNote>) {
    let Ok(mut read) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = read.by_ref().take(MAX_PER_FOLDER).flatten().collect();
    let rest = read.count();
    if rest > 0 {
        notes.push(FileNote { path: dir.display().to_string(), entries: 0, error: Some(format!("{rest} entries not read (over {MAX_PER_FOLDER} in one folder)")) });
    }
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().to_string();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        let note = |why: &str| FileNote { path: path.display().to_string(), entries: 0, error: Some(why.to_string()) };
        if meta.file_type().is_symlink() {
            notes.push(note("is a link: not followed"));
        } else if meta.is_dir() {
            if depth + 1 > MAX_DEPTH {
                notes.push(note("is too deep: skipped"));
            } else {
                walk(root, &path, depth + 1, out, notes);
            }
        } else if rel.ends_with(".md") && meta.is_file() {
            out.push(rel);
        }
    }
}

fn take_folder(out: &mut Scan, root: &Path, prefix: &str, place: &str) {
    if !root.is_dir() || std::fs::symlink_metadata(root).is_ok_and(|m| m.file_type().is_symlink()) {
        return;
    }
    let (mut rels, mut notes) = (Vec::new(), Vec::new());
    walk(root, root, 0, &mut rels, &mut notes);
    out.files.append(&mut notes);
    let mut n = 0;
    let total = rels.len();
    for (i, rel) in rels.into_iter().enumerate() {
        if out.commands.len() >= MAX_FILES {
            let left = total - i;
            out.files.push(FileNote { path: root.display().to_string(), entries: 0, error: Some(format!("{left} commands not read (over {MAX_FILES} in all)")) });
            break;
        }
        let path = root.join(&rel);
        match read_command(&path).and_then(|raw| convert(format!("{prefix}{rel}"), &rel, place.to_string(), path.clone(), &raw)) {
            Ok(c) => {
                n += 1;
                out.commands.push(c);
            }
            Err(e) => out.files.push(FileNote { path: path.display().to_string(), entries: 0, error: Some(e) }),
        }
    }
    out.files.push(FileNote { path: root.display().to_string(), entries: n, error: None });
}

/// Read the commands under `home`. Nothing is run, nothing outside the files is read.
pub fn scan(home: &Path) -> Scan {
    let mut out = Scan::default();
    take_folder(&mut out, &home.join(".claude/commands"), "user:", "Claude Code, for all projects");
    let doc = std::fs::symlink_metadata(home.join(".claude.json"))
        .ok()
        .filter(|m| m.is_file() && m.len() <= MAX_CLAUDE_JSON)
        .and_then(|_| std::fs::read(home.join(".claude.json")).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let mut folders: Vec<String> = doc.as_ref().and_then(|d| d.get("projects")).and_then(|p| p.as_object()).map(|m| m.keys().cloned().collect()).unwrap_or_default();
    folders.sort();
    if folders.len() > MAX_FOLDERS {
        out.files.push(FileNote { path: home.join(".claude.json").display().to_string(), entries: 0, error: Some(format!("{} project folders not read (over {MAX_FOLDERS})", folders.len() - MAX_FOLDERS)) });
    }
    for folder in folders.into_iter().take(MAX_FOLDERS) {
        let dir = PathBuf::from(&folder);
        if !dir.is_absolute() || dir.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            continue;
        }
        take_folder(&mut out, &dir.join(".claude/commands"), &format!("project:{folder}:"), &format!("Claude Code, project {folder}"));
    }
    out
}

/// The `SKILL.md` of a command.
pub fn skill_text(c: &Command) -> String {
    kagent_core::skills::file::render(&c.name, &c.description, "", &c.body)
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// What was written: the skill's name and the hash of its text.
pub fn hash_of_skill(c: &Command) -> String {
    hash(&skill_text(c))
}

/// Write each command as a skill under `imported_root`, one step each, never over a name.
/// Returns what happened and the KEYS of the commands that were written (a second command of the same name is not one of them).
pub async fn import(commands: &[Command], installed: &[Installed], imported_root: &Path) -> (ImportOutcome, Vec<String>) {
    let mut out = ImportOutcome::default();
    let mut written: Vec<String> = Vec::new();
    let staging = copy::staging_dir(imported_root);
    let _ = tokio::fs::create_dir_all(imported_root).await;
    for c in commands {
        let dest = imported_root.join(&c.name);
        if taken(&c.name, installed, imported_root) {
            out.skipped.push(Skipped { name: c.name.clone(), reason: NAME_EXISTS.into() });
            continue;
        }
        let done = async {
            let fresh = staging.join(format!("{:08x}-cmd", rand::random::<u32>()));
            tokio::fs::create_dir_all(&fresh).await?;
            let written = tokio::fs::write(fresh.join("SKILL.md"), skill_text(c)).await;
            let moved = match written {
                Ok(()) => copy::move_in(&fresh, &dest).await,
                Err(e) => Err(e),
            };
            if moved.is_err() {
                let _ = tokio::fs::remove_dir_all(&fresh).await;
            }
            moved
        }
        .await;
        match done {
            Ok(()) => {
                out.imported.push(c.name.clone());
                written.push(c.key.clone());
            }
            Err(e) => out.skipped.push(Skipped { name: c.name.clone(), reason: super::reason_of(&e) }),
        }
    }
    let _ = tokio::fs::remove_dir(&staging).await;
    (out, written)
}

/// Where each written skill came from: one record per command that was WRITTEN.
pub fn records(commands: &[Command], written: &[String]) -> Vec<ImportRecord> {
    commands.iter().filter(|c| written.contains(&c.key)).map(|c| ImportRecord { name: c.name.clone(), source: "Claude Code command".into(), path: c.path.clone(), hash: hash_of_skill(c) }).collect()
}
