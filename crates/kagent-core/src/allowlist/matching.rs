//! Matching a shell command against the list, on the PARSED command (allow-list.md section 3): one plain simple
//! command, its program resolved through the fixed path and trusted, each argument against its pattern, anchored, the
//! count fixed unless the entry has a trailing list. Fail closed: every doubt is "no match", with the reason.

use std::path::{Path, PathBuf};

use super::program::resolve_program;
use super::refuse::{file_refusal, option_refusal, program_refusal, sensitive};
use super::{Entry, Pattern};
use crate::agent::hooks::protect;

/// The entry a command matched, and what runs: the entry's program and the arguments (a path in its resolved form).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matched {
    pub id: String,
    pub argv: Vec<String>,
}

fn base(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// The entry `command` matches when run in `cwd`, or why none does.
pub fn match_command(entries: &[Entry], command: &str, cwd: Option<&str>) -> Result<Matched, String> {
    if entries.is_empty() {
        return Err("the list of allowed commands is empty".into());
    }
    let argv = crate::safety::simple_argv(command)
        .ok_or("not one plain command: no operators, substitutions, redirections, globs, ~, $, quotes left open or a second command")?;
    if let Some(why) = crate::safety::destructive_reason(command) {
        return Err(format!("{why}: destructive asks every time"));
    }
    // An install and a search of the whole disk ask every time (allow-list.md classes J and K).
    if let Some(why) = crate::platform::installs::install_reason(command) {
        return Err(why);
    }
    if crate::safety::wide_search::whole_disk(command) {
        return Err(format!("{}: asks every time", crate::safety::wide_search::REASON));
    }
    if protect::protected_command(command, cwd) || protect::journal_command(command) || protect::refusal(command, cwd).is_some() {
        return Err("it touches KAgent's own configuration, a credential or KAgent's API".into());
    }
    if let Some(dir) = cwd {
        if std::fs::canonicalize(dir).is_ok_and(|d| sensitive(&d)) || sensitive(Path::new(dir)) {
            return Err("its working folder is a sensitive place".into());
        }
    }
    if let Some(why) = program_refusal(base(&argv[0])) {
        return Err(why);
    }
    let real = resolve_program(&argv[0])?;
    if let Some(why) = file_refusal(&real) {
        return Err(why);
    }
    let real = real.to_string_lossy().to_string();
    if let Some(why) = program_refusal(base(&real)) {
        return Err(why);
    }
    if let Some(why) = argv[1..].iter().find_map(|a| option_refusal(base(&real), a)) {
        return Err(why);
    }
    for e in entries.iter().filter(|e| e.program == real) {
        if let Some(args) = match_args(e, &argv[1..]) {
            let mut run = vec![real.clone()];
            run.extend(args);
            return Ok(Matched { id: e.id.clone(), argv: run });
        }
    }
    Err(format!("no entry for {real} matches these arguments"))
}

fn match_args(e: &Entry, args: &[String]) -> Option<Vec<String>> {
    let n = e.args.len();
    if args.len() < n {
        return None;
    }
    let extra = args.len() - n;
    if extra > 0 && e.rest.as_ref().is_none_or(|r| extra > r.max as usize) {
        return None;
    }
    let patterns = e.args.iter().chain(std::iter::repeat_n(e.rest.as_ref().map(|r| &r.pattern), extra).flatten());
    patterns.zip(args).map(|(p, a)| match_one(p, a)).collect()
}

/// One argument against one pattern, whole: what runs for it (a path resolved), or `None`.
pub(super) fn match_one(p: &Pattern, arg: &str) -> Option<String> {
    let option = arg.starts_with('-');
    match p {
        Pattern::Literal { value } => (arg == value).then(|| arg.to_string()),
        Pattern::OneOf { values } => values.iter().any(|v| v == arg).then(|| arg.to_string()),
        Pattern::Integer { min, max } => {
            let ok = !arg.is_empty() && arg.len() <= 18 && arg.bytes().all(|b| b.is_ascii_digit());
            ok.then(|| arg.parse::<u64>().ok()).flatten().filter(|v| (min..=max).contains(&v)).map(|_| arg.to_string())
        }
        Pattern::Name {} => {
            let first = arg.chars().next()?;
            let ok = !option
                && arg.len() <= 128
                && (first.is_ascii_alphanumeric() || first == '_')
                && arg.chars().all(|c| c.is_ascii_alphanumeric() || "._+@:-".contains(c));
            ok.then(|| arg.to_string())
        }
        Pattern::Path { under } => path_under(arg, Path::new(under)).map(|p| p.to_string_lossy().to_string()),
    }
}

/// An absolute path with no `.`, `..` or empty part, whose resolved form is `under` or inside it and in no sensitive
/// place. A part that does not exist yet must not exist at all, not even as a dangling link.
pub(super) fn path_under(arg: &str, under: &Path) -> Option<PathBuf> {
    let rest = arg.strip_prefix('/')?;
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
        return None;
    }
    // The longest prefix that exists, resolved; the parts after it are appended as names.
    let mut k = parts.len();
    let resolved = loop {
        let prefix: PathBuf = std::iter::once("/").chain(parts[..k].iter().copied()).collect();
        if let Ok(real) = std::fs::canonicalize(&prefix) {
            break real;
        }
        if std::fs::symlink_metadata(&prefix).is_ok() {
            return None;
        }
        k = k.checked_sub(1)?;
    };
    let full: PathBuf = parts[k..].iter().fold(resolved, |p, part| p.join(part));
    (full.starts_with(under) && !sensitive(&full)).then_some(full)
}
