//! What the agent may not do with the owner's backups (backup.md section 8; security work). A backup holds what the agent is refused
//! elsewhere (the time records, captures that wait for review), so the folder and every file with a backup's name count as credentials.
//! Unpacking one, or making one with keys in it, is refused; making one gets a card in every mode.

use std::path::{Path, PathBuf};

use super::boundary::{glob, known_vars, patterns, INSTEAD};
use super::{base, dirs, tilde, Credential};
use crate::safety::shape::{line, variants, Cmd, Role};

const PROGRAM: &str = "kagentd";
const WHAT: &str = "a backup of KAgent, with the owner's conversations and records";
const WILD: [char; 4] = ['*', '?', '[', '\u{1}'];

/// The default folder of the backups: beside `<data>`, so that whoever deletes KAgent's folders does not delete them.
pub fn backups_folder(data: &Path) -> PathBuf {
    data.with_file_name(if std::env::var_os("KAGENT_HOME").is_some() { "backups" } else { "kagent-backups" })
}

pub(super) fn credentials(data: &Path) -> Vec<Credential> {
    vec![Credential { path: backups_folder(data), what: WHAT, folder: true }]
}

/// `kagent-*.tar.gz`, `kagent-*.gpg`, `kagent-*.partial`.
fn is_name(name: &str) -> bool {
    name.starts_with("kagent-") && [".tar.gz", ".gpg", ".partial"].iter().any(|e| name.ends_with(e))
}

/// A file with a backup's name, wherever it lies.
pub(super) fn is_backup(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(is_name)
}

pub(super) fn credential(path: &Path) -> Credential {
    Credential::file(path.to_path_buf(), WHAT)
}

/// The backup a name with a wildcard stands for: one that is there now, or one whose name it spells out (`kagent-*.tar.gz`).
pub(super) fn covered(text: &str, base: &Path) -> Option<PathBuf> {
    patterns(text, base).into_iter().find_map(|p| {
        let name: Vec<char> = p.file_name()?.to_str()?.chars().collect();
        let written: String = name.iter().collect();
        if is_name(&written) && written.contains(WILD) {
            return Some(p);
        }
        let dir = p.parent().filter(|d| !d.to_string_lossy().contains(WILD))?;
        let there = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned());
        there.filter(|n| is_name(n)).find(|n| glob(&name, &n.chars().collect::<Vec<_>>())).map(|n| dir.join(n))
    })
}

/// The words after `backup` when `c` runs `kagentd backup`, also behind another program (`cargo run -p kagentd -- backup`, `timeout 9 kagentd ...`).
fn after(c: &Cmd) -> Option<Vec<String>> {
    if c.role() == Role::Prose {
        return None;
    }
    let mut words: Vec<&str> = c.before.iter().map(|w| w.text.as_str()).collect();
    words.push(&c.name);
    words.extend(c.args.iter().map(|w| w.text.as_str()));
    let at = words.iter().position(|w| w.rsplit('/').next() == Some(PROGRAM))?;
    let then = words[at..].iter().position(|w| *w == "backup")? + at + 1;
    Some(words[then..].iter().map(|w| w.to_string()).collect())
}

fn has(words: &[String], one: &str) -> bool {
    words.iter().any(|w| w == one)
}

/// `kagentd backup list` and `verify` as the program itself, which show names, sizes and times: their file is not a read of its content.
pub(super) fn only_shows(c: &Cmd) -> bool {
    c.name == PROGRAM && c.args.first().is_some_and(|w| w.text == "backup") && c.args.get(1).is_some_and(|w| matches!(w.text.as_str(), "list" | "verify"))
}

fn runs(command: &str) -> Vec<Vec<String>> {
    variants(command, &known_vars()).iter().flat_map(|text| line(text).cmds.iter().filter_map(after).collect::<Vec<_>>()).collect()
}

/// Why a command is refused for unpacking a backup or for putting keys into one.
pub(super) fn refusal(command: &str) -> Option<String> {
    let found = runs(command).into_iter().find(|w| has(w, "restore") || w.iter().any(|w| w.starts_with("--with-keys")))?;
    let does = if has(&found, "restore") { "unpacks a backup of KAgent, with the owner's conversations and records" } else { "writes KAgent's keys into a file" };
    Some(format!("refused: this {does}; only the owner does that, in any permission mode. {INSTEAD}."))
}

/// The card's sentence of a command that makes a backup: where the file goes.
pub fn backup_made(command: &str, cwd: Option<&str>) -> Option<String> {
    let made = runs(command).into_iter().find(|w| !matches!(w.first().map(String::as_str), Some("list" | "verify")) && !has(w, "--dry-run"))?;
    let to = made.iter().position(|w| w == "--to").and_then(|i| made.get(i + 1)).map(|t| super::resolve(t, &base(cwd))).unwrap_or_else(|| backups_folder(&dirs().1));
    Some(format!("writes a file with all of KAgent's conversations and settings to {}, and removes old backups there", tilde(&to)))
}
