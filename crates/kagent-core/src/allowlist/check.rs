//! The checks of an entry when the owner adds or edits it, and again when it is loaded (allow-list.md section 4):
//! the program, every pattern, and the entry's words through the existing detectors. Refused with the reason in words.

use std::path::Path;

use super::program::resolve_program;
use super::refuse::{file_refusal, is_root_folder, option_refusal, program_refusal, sensitive};
use super::{Entry, EntryInput, Pattern, Rest, Source};
use crate::agent::hooks::protect;

pub const MAX_ARGS: usize = 16;
pub const MAX_REST: u32 = 32;
pub const MAX_ENTRIES: usize = 200;
const MAX_VALUES: usize = 16;
const MAX_LITERAL: usize = 256;
const MAX_INTEGER: u64 = 999_999_999_999_999_999;

fn base(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// A program of the list: resolved and trusted, and of no refused class by the name typed or the file found.
fn program_ok(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    if let Some(why) = crate::safety::hidden_reason(typed) {
        return Err(why);
    }
    if let Some(why) = program_refusal(base(typed)) {
        return Err(why);
    }
    let real = resolve_program(typed)?;
    if let Some(why) = file_refusal(&real) {
        return Err(why);
    }
    let real = real.to_string_lossy().to_string();
    if let Some(why) = program_refusal(base(&real)) {
        return Err(format!("{typed} is {real}, which {}", why.split_once(' ').map_or(why.as_str(), |(_, w)| w)));
    }
    Ok(real)
}

/// A word the owner wrote: printable, one plain word as `safety::simple_argv` reads it, no quote.
fn value_ok(v: &str, program: &str) -> Result<(), String> {
    if v.is_empty() || v.chars().count() > MAX_LITERAL {
        return Err(format!("a value is 1 to {MAX_LITERAL} characters"));
    }
    if let Some(why) = crate::safety::hidden_reason(v) {
        return Err(why);
    }
    if let Some(c) = v.chars().find(|c| crate::safety::NOT_PLAIN.contains(*c) || *c == '\'' || *c == '"' || c.is_whitespace()) {
        return Err(format!("'{v}': the character {c:?} is not plain (no operators, quotes, spaces, globs, ~ or $)"));
    }
    if let Some(why) = option_refusal(base(program), v) {
        return Err(why);
    }
    if v.starts_with('/') && (sensitive(Path::new(v)) || std::fs::canonicalize(v).is_ok_and(|p| sensitive(&p))) {
        return Err(format!("{v}: a sensitive place: KAgent's own files or a credential (class G)"));
    }
    Ok(())
}

fn pattern_ok(p: &Pattern, program: &str) -> Result<Pattern, String> {
    Ok(match p {
        Pattern::Literal { value } => {
            value_ok(value, program)?;
            p.clone()
        }
        Pattern::OneOf { values } => {
            if values.is_empty() || values.len() > MAX_VALUES {
                return Err(format!("one of: 1 to {MAX_VALUES} values"));
            }
            let mut out: Vec<String> = Vec::new();
            for v in values {
                value_ok(v, program)?;
                if !out.contains(v) {
                    out.push(v.clone());
                }
            }
            Pattern::OneOf { values: out }
        }
        Pattern::Integer { min, max } => {
            if min > max || *max > MAX_INTEGER {
                return Err(format!("a whole number: from 0 up to {MAX_INTEGER}, and min not above max"));
            }
            p.clone()
        }
        Pattern::Path { under } => Pattern::Path { under: folder_ok(under)? },
        Pattern::Name {} => p.clone(),
    })
}

/// The folder of a path pattern: absolute, existing, resolved, not `/`, not a sensitive place.
fn folder_ok(under: &str) -> Result<String, String> {
    if !under.starts_with('/') || crate::safety::hidden_reason(under).is_some() {
        return Err(format!("'{under}': a path pattern names an absolute folder"));
    }
    let real = std::fs::canonicalize(under).map_err(|_| format!("{under} does not exist"))?;
    if !real.is_dir() {
        return Err(format!("{under} is not a folder"));
    }
    if is_root_folder(&real) {
        return Err("a path under / is the whole disk: name a folder".into());
    }
    if sensitive(Path::new(under)) || sensitive(&real) {
        return Err(format!("{under}: a sensitive place: KAgent's own files or a credential (class G)"));
    }
    Ok(real.to_string_lossy().to_string())
}

/// Every command the entry can stand for, as far as its words go (`oneOf` value by value, the trailing list absent and
/// once), each run through the existing detectors (classes F and G). A `name`, `integer` or `path` stands as a
/// placeholder: the detectors run again on the real command at every match. More combinations than `MAX_COMBOS`:
/// refused, as it cannot be checked.
const MAX_COMBOS: usize = 4096;

fn slot(p: &Pattern) -> Vec<String> {
    match p {
        Pattern::Literal { value } => vec![value.clone()],
        Pattern::OneOf { values } => values.clone(),
        Pattern::Path { under } => vec![under.clone()],
        Pattern::Integer { min, .. } => vec![min.to_string()],
        Pattern::Name {} => vec!["x".into()],
    }
}

fn words_ok(typed: &str, program: &str, args: &[Pattern], rest: Option<&Rest>) -> Result<(), String> {
    let mut slots: Vec<Vec<String>> = vec![vec![base(typed.trim()).to_string(), base(program).to_string()]];
    slots.extend(args.iter().map(slot));
    let mut tails = vec![None];
    if let Some(r) = rest {
        tails.push(Some(slot(&r.pattern)));
    }
    for tail in tails {
        let all: Vec<&Vec<String>> = slots.iter().chain(tail.as_ref()).collect();
        let count = all.iter().try_fold(1usize, |n, s| n.checked_mul(s.len()).filter(|n| *n <= MAX_COMBOS));
        if count.is_none() {
            return Err(format!("the entry stands for more than {MAX_COMBOS} commands; it cannot be checked: split it"));
        }
        let mut texts = vec![String::new()];
        for s in &all {
            texts = texts.iter().flat_map(|t| s.iter().map(move |w| if t.is_empty() { w.clone() } else { format!("{t} {w}") })).collect();
        }
        for text in texts {
            if let Some(why) = crate::safety::destructive_reason(&text) {
                return Err(format!("{text}: {why} (class F: destructive asks every time)"));
            }
            if let Some(why) = crate::platform::installs::install_reason(&text) {
                return Err(format!("{text}: {why} (class J)"));
            }
            if crate::safety::wide_search::whole_disk(&text) {
                return Err(format!("{text}: {} (class K: asks every time)", crate::safety::wide_search::REASON));
            }
            if protect::protected_command(&text, None) || protect::journal_command(&text) || protect::refusal(&text, None).is_some() {
                return Err(format!("{text}: it touches KAgent's own configuration, a credential or KAgent's API (class G)"));
            }
        }
    }
    Ok(())
}

/// The entry the owner asks for, checked: `id`, `source` and `added_at` are the caller's.
pub fn check_entry(input: &EntryInput) -> Result<Entry, String> {
    if input.note.chars().count() > 200 || crate::safety::hidden_reason(&input.note).is_some() {
        return Err("the note is at most 200 plain characters".into());
    }
    let program = program_ok(&input.program)?;
    if input.args.len() > MAX_ARGS {
        return Err(format!("at most {MAX_ARGS} arguments"));
    }
    let args = input.args.iter().map(|p| pattern_ok(p, &program)).collect::<Result<Vec<_>, _>>()?;
    let rest = match &input.rest {
        Some(r) if r.max == 0 || r.max > MAX_REST => return Err(format!("a trailing list takes 1 to {MAX_REST} more")),
        Some(r) => Some(Rest { pattern: pattern_ok(&r.pattern, &program)?, max: r.max }),
        None => None,
    };
    words_ok(&input.program, &program, &args, rest.as_ref())?;
    Ok(Entry { id: String::new(), program, args, rest, note: input.note.trim().to_string(), source: Source::Owner, added_at: String::new(), uses: 0, last_used: None })
}

/// A stored entry checked again (on load): the same checks, and its program still resolves to itself.
pub fn recheck(e: &Entry) -> Result<(), String> {
    let again = check_entry(&EntryInput { program: e.program.clone(), args: e.args.clone(), rest: e.rest.clone(), note: e.note.clone() })?;
    if !again.same_rule(e) {
        return Err("the entry is not what it was when it was saved (its program or a folder moved)".into());
    }
    Ok(())
}

/// The NARROWEST entry for a command (the card's Always, a carried-over rule): the program as typed, every argument a
/// literal of exactly what was typed, nothing after them.
pub fn literal_entry(command: &str) -> Result<Entry, String> {
    let argv = crate::safety::simple_argv(command).ok_or_else(|| format!("'{command}' is not one plain command (class H)"))?;
    if argv.len() > MAX_ARGS + 1 {
        return Err(format!("at most {MAX_ARGS} arguments"));
    }
    let args = argv[1..].iter().map(|a| Pattern::Literal { value: a.clone() }).collect();
    check_entry(&EntryInput { program: argv[0].clone(), args, rest: None, note: String::new() })
}
