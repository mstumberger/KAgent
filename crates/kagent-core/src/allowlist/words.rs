//! An entry in words, for Settings -> Tools (allow-list.md section 6).

use super::{Entry, Pattern};

pub fn pattern_words(p: &Pattern) -> String {
    match p {
        Pattern::Literal { value } => value.clone(),
        Pattern::OneOf { values } => format!("one of {}", values.join(", ")),
        Pattern::Integer { min, max } => format!("a whole number from {min} to {max}"),
        Pattern::Path { under } => format!("a path under {under}"),
        Pattern::Name {} => "a simple name (letters, digits, . _ + @ : -)".into(),
    }
}

/// `git (/usr/bin/git) log, one of --oneline, --stat, then up to 4 more: a path under /home/o/work`.
pub fn entry_words(e: &Entry) -> String {
    let base = e.program.rsplit('/').next().unwrap_or(&e.program);
    let args: Vec<String> = e.args.iter().map(pattern_words).collect();
    let mut out = format!("{base} ({})", e.program);
    if !args.is_empty() {
        out.push(' ');
        out.push_str(&args.join(", "));
    }
    match &e.rest {
        Some(rest) => out.push_str(&format!(", then up to {} more: {}", rest.max, pattern_words(&rest.pattern))),
        None if e.args.is_empty() => out.push_str(" with no arguments"),
        None => {}
    }
    out
}
