//! Whether a command line changes one of KAgent's own files (hooks.md section 5): it asks in every mode, and its card names the file.

use std::path::{Path, PathBuf};

use super::boundary::{braces, known_vars, patterns};
use super::{base, cd_target_word, forms, gateway, protected, resolve, Protected};
use crate::safety::shape::{line, variants, Cmd, Redir};

/// The protected file or folder a name of a command stands for, a folder above one, or (with a wildcard) something that covers one.
fn hit(text: &str, bases: &[PathBuf], protected: &Protected) -> Option<PathBuf> {
    braces(text).iter().find_map(|text| {
        bases.iter().find_map(|b| {
            if text.contains(['*', '?', '[']) {
                return patterns(text, b).into_iter().find(|p| protected.wildcard_covers(p));
            }
            forms(text, b).into_iter().find(|p| protected.holds_or_above(p))
        })
    })
}

/// Whether `text` names one of KAgent's own files or credentials, a folder above one, or (with a wildcard) covers one: no folder of a
/// conversation makes such a name the conversation's own (full-control.md section 2.1).
pub(crate) fn own_or_above(text: &str, base: &Path) -> bool {
    let protected = protected();
    if hit(text, &[base.to_path_buf()], &protected).is_some() {
        return true;
    }
    let above = |p: &Path| protected.folders.iter().any(|d| d.starts_with(p)) || protected.credentials.iter().any(|c| c.path.starts_with(p));
    !text.contains(['*', '?', '[']) && braces(text).iter().flat_map(|t| forms(t, base)).any(|p| protected.credential(&p) || above(&p))
}

/// The file of KAgent's own that a command line changes: a part of it redirects into such a file, edits it in place (`tee`, `sed -i`),
/// removes it or links to it, moves it or something into its place, or copies into it. A `cd` in the line is followed, from `cwd`;
/// every folder the line was in counts. Redirects are read as bash reads them: a `>` in quotes, in an argument of an interpreter or in
/// a here-document that is only data is none. `$HOME` and the variables the line sets are put in place first.
/// A line that names the program or the unit of the Gateway counts whatever it does with it (remote.md section 3.3).
pub fn protected_change(command: &str, cwd: Option<&str>) -> Option<PathBuf> {
    let protected = protected();
    variants(command, &known_vars()).iter().find_map(|text| gateway::names_program(text).then(|| gateway::PROGRAM.into()).or_else(|| change_in(text, cwd, &protected)))
}

/// Whether a command of the line changes one of `protected`, read as `protected_change` reads it.
pub(super) fn changes_one(command: &str, cwd: Option<&str>, protected: &Protected) -> bool {
    variants(command, &known_vars()).iter().any(|text| change_in(text, cwd, protected).is_some())
}

fn change_in(command: &str, cwd: Option<&str>, protected: &Protected) -> Option<PathBuf> {
    let mut bases = vec![base(cwd)];
    for c in &line(command).cmds {
        if let Some(found) = changes(c, &bases, protected) {
            return Some(found);
        }
        if let Some(dir) = cd_target_word(c) {
            // The latest folder first; the earlier ones stay, for what runs after a subshell.
            let next = resolve(&dir, &bases[0]);
            bases.retain(|b| *b != next);
            bases.insert(0, next);
            bases.truncate(16);
        }
    }
    None
}

pub fn protected_command(command: &str, cwd: Option<&str>) -> bool {
    protected_change(command, cwd).is_some()
}

/// Whether a line reads the daemon's journal, whose old entries may hold the start line with the token (token-guard.md section 2).
pub fn journal_command(command: &str) -> bool {
    line(command).cmds.iter().any(|c| c.name == "journalctl" && c.args.iter().any(|a| a.text.contains("kagent")))
}

fn changes(c: &Cmd, bases: &[PathBuf], protected: &Protected) -> Option<PathBuf> {
    let at = |t: &str| hit(t, bases, protected);
    let written = c.writes.iter().filter(|(kind, w)| !(*kind == Redir::DupOrOutput && w.text.chars().all(|ch| ch.is_ascii_digit() || ch == '-')));
    if let Some(found) = written.map(|(_, w)| w).find_map(|w| at(&w.text)) {
        return Some(found);
    }
    let args: Vec<&str> = c.args.iter().map(|w| w.text.as_str()).collect();
    let operands = || args.iter().copied().filter(|a| !a.starts_with('-'));
    let files = || operands().find_map(at);
    match c.name.as_str() {
        // sqlite3 opens a database to change it as much as to read it (the network guard's registry in `net.sqlite`).
        "rm" | "rmdir" | "tee" | "ln" | "truncate" | "shred" | "unlink" | "sqlite3" => files(),
        "sed" => args.iter().any(|a| a.starts_with("--in-place") || (a.starts_with('-') && !a.starts_with("--") && a.contains('i'))).then(files).flatten(),
        "dd" => args.iter().filter_map(|a| a.strip_prefix("of=")).find_map(at),
        "mv" | "cp" => {
            // What it moves or copies into: the last operand, or `-t` / `--target-directory`.
            let target = args
                .iter()
                .position(|a| *a == "-t" || *a == "--target-directory")
                .and_then(|j| args.get(j + 1))
                .copied()
                .or_else(|| args.iter().find_map(|a| a.strip_prefix("--target-directory=")));
            target.and_then(at).or_else(|| operands().next_back().and_then(at)).or_else(|| (c.name == "mv").then(files).flatten())
        }
        _ => None,
    }
}

/// The sentence of the card: which of KAgent's own files.
pub fn change_reason(path: &Path) -> String {
    if path == Path::new(gateway::PROGRAM) {
        return format!("names {}, the program that lets the owner's phone in: it may start, stop or replace it", gateway::PROGRAM);
    }
    format!("changes KAgent's own files ({}): its settings, rules, records or program", super::tilde(path))
}
