//! Potentially destructive actions: always confirmed by the user, in every permission
//! mode including full control (docs/specs/tools.md section 16). Owner report: with
//! full control, "Should we reboot?" (a question) and the mis-heard words "Ezel" and "b"
//! each rebooted the PC without asking. The daemon enforces this; the model cannot skip it.

pub(crate) mod handed;
mod lex;
mod lex_fd;
mod lex_here;
mod search_args;
mod stdin;
mod programs;
mod root;
mod scan;
mod wrappers;
pub mod cluster;
pub mod desk_input;
pub mod loss;
pub(crate) mod shape;
pub mod talk;
pub mod wide_search;
pub mod worklog;

pub use programs::{programs, Program};

/// The files and folders a `grep`, `rg` or `ag` with `args` searches (`.` when it names none).
pub(crate) fn searched_paths(name: &str, args: &[String]) -> Vec<String> {
    search_args::paths(name, args)
}

/// The scanner cannot read the line surely.
pub(crate) fn odd(cmd: &str) -> bool {
    scan::scan(cmd).odd
}

/// `sudo`, `doas`, `pkexec`...
pub(crate) fn is_root(program: &str) -> bool {
    root::is_root(program)
}

pub(crate) fn is_shell(name: &str) -> bool {
    scan::SHELLS.contains(&name)
}

/// A shell command line that can lose data or the session: deletes, overwrites, kills,
/// power actions, disk/partition tools, destructive git.
pub fn looks_destructive(cmd: &str) -> bool {
    destructive_reason(cmd).is_some()
}

/// Why a command line looks destructive, in a few words (a root shell card says it, priv-ops.md section 7). A danger word counts where a
/// program runs, not anywhere in the text (tools.md section 16); the card of a call names the object too (`loss::losses`).
pub fn destructive_reason(cmd: &str) -> Option<&'static str> {
    loss::first_class(cmd).map(loss::Class::words)
}

/// The danger a prose text speaks of, by its words alone: a task for a coding tool, or a sentence typed to another agent.
pub fn mentions_danger(text: &str) -> Option<&'static str> {
    loss::mentioned(text).first().map(|c| c.words()).or_else(|| scan::destructive_redirect(text).then(|| loss::Class::Overwrite.words()))
}

/// A character that is invisible, moves the cursor, or changes the reading direction (control characters but the plain
/// space, bidirectional overrides and isolates, zero-width and other invisible code points, private-use and tag
/// characters): a root command holding one may run something else than what the card showed (priv-ops.md section 7).
/// The helper has the same list (`kagent-priv` `ops::hidden_char`).
pub fn hidden_char(c: char) -> bool {
    let u = c as u32;
    (c.is_control() && c != ' ')
        || matches!(u, 0x00AD | 0x034F | 0x061C | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x180E | 0x3164 | 0xFEFF | 0xFFA0)
        || (0x200B..=0x200F).contains(&u)
        || (0x2028..=0x202E).contains(&u)
        || (0x2060..=0x206F).contains(&u)
        || (0xFFF0..=0xFFFB).contains(&u)
        || (0xE000..=0xF8FF).contains(&u)
        || (0xE0000..=0xE007F).contains(&u)
        || u >= 0xF0000
}

/// `text` with every hidden character written as `U+XXXX`, so it can be seen (text of another program on a card, for a model and on the
/// page: coders.md section 7.2). `newlines`: a line break stays one (the read text of a conversation).
pub fn shown(text: &str, newlines: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if hidden_char(c) && !(newlines && c == '\n') {
            out.push_str(&format!("U+{:04X}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// Why a root command is refused for its characters, if it is.
pub fn hidden_reason(cmd: &str) -> Option<String> {
    cmd.chars().find(|c| hidden_char(*c)).map(|c| format!("the command holds a hidden or direction-changing character (U+{:04X}: a control, invisible or bidirectional character), so what the card shows may not be what runs; write it with plain printable characters on one line", c as u32))
}

/// The characters a command of the allow list may not hold anywhere, quoted or not (allow-list.md section 3.2):
/// operators, substitutions, redirections, globs, brace and tilde expansion, comments and escapes.
pub const NOT_PLAIN: &str = ";&|<>()$`\\#*?[]{}~\n\r";

/// The words of a command line that is exactly one simple command of plain words (allow-list.md section 3.2), after
/// the quote removal of bash; `None` for anything else: one of `NOT_PLAIN`, a hidden character, a word with an
/// expansion, an operator, a redirect, something the lexer finds odd, writing a file or running as root.
pub fn simple_argv(cmd: &str) -> Option<Vec<String>> {
    if cmd.chars().any(|c| NOT_PLAIN.contains(c) || hidden_char(c)) {
        return None;
    }
    let mut s = scan::Scan::default();
    let toks = lex::lex(cmd, 0, &mut s);
    if s.odd || s.file_redirect || s.root {
        return None;
    }
    let mut out = Vec::new();
    for t in toks {
        match t {
            lex::Tok::Word(w) if !w.expand => out.push(w.text),
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

/// A shell command line that runs a program as root (`sudo`, `doas`, `pkexec`, `su`, `run0`
/// at a command position, tools.md section 5): assessed like `sudo: true`.
pub fn runs_as_root(cmd: &str) -> bool {
    scan::scan(cmd).root
}

#[cfg(test)]
mod tests;
