//! The shell scanner (tools.md section 5): which redirects of a command line write a file,
//! and which nested command strings it runs. Hand-written, no shell-parsing crate. It
//! fails closed: what it cannot read surely is reported as `odd`.

use super::lex::{lex, Redir, Tok, Word};
use super::root::{base, body_root, is_root, program};

/// What a command line does, as far as the assessment cares.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scan {
    /// A redirect writes a file: an absolute path that is not an allowed device, or a
    /// target with a variable or a substitution in it.
    pub file_redirect: bool,
    /// Something the scanner cannot read surely (unbalanced quotes, `>(...)`, `<<<` for a program that may run it,
    /// `eval`, a redirect without a target, too deep a nesting).
    pub odd: bool,
    /// A `<<<` stands in it (`scan` says whether it is odd).
    pub here_string: bool,
    /// A program runs as root.
    pub root: bool,
}

impl Scan {
    pub fn merge(&mut self, o: Scan) {
        self.file_redirect |= o.file_redirect;
        self.odd |= o.odd;
        self.here_string |= o.here_string;
        self.root |= o.root;
    }
}

/// Nested command strings deeper than this are odd.
const MAX_DEPTH: usize = 8;

/// Targets a redirect may write without being destructive (exact names only).
const ALLOWED: &[&str] = &["/dev/null", "/dev/stdout", "/dev/stderr", "/dev/tty"];

/// Programs whose `-c` cluster (`-lc`, `-ec`) takes a command string.
pub(super) const SHELLS: &[&str] = &["sh", "bash", "dash", "zsh", "ksh", "mksh", "fish", "busybox"];

pub fn scan(cmd: &str) -> Scan {
    let mut out = scan_at(cmd, 0);
    // A here-string is only text when every program of the line reads it as text (`jq . <<< "$x"`); a shell would run it.
    out.odd |= out.here_string && !bodies_are_data(cmd);
    out
}

/// A redirect in `cmd` writes a file, or the text has a `>` and an odd construct.
pub fn destructive_redirect(cmd: &str) -> bool {
    let s = scan(cmd);
    s.file_redirect || (s.odd && cmd.contains('>'))
}

pub(super) fn scan_at(cmd: &str, depth: usize) -> Scan {
    let mut out = Scan::default();
    if depth > MAX_DEPTH {
        out.odd = true;
        out.root = true;
        return out;
    }
    let toks = lex(cmd, depth, &mut out);
    let data = toks.iter().any(|t| matches!(t, Tok::HereBody { .. })) && bodies_are_data(cmd);
    let mut words: Vec<Word> = Vec::new();
    let mut it = toks.into_iter().peekable();
    while let Some(t) = it.next() {
        match t {
            Tok::Word(w) => words.push(w),
            Tok::Op { .. } => command(&std::mem::take(&mut words), depth, &mut out),
            Tok::HereBody { text, literal } => here_body(&text, literal, data, depth, &mut out),
            Tok::Redir(kind) => match it.peek() {
                Some(Tok::Word(_)) => {
                    let Some(Tok::Word(target)) = it.next() else { unreachable!() };
                    if writes_file(kind, &target) {
                        out.file_redirect = true;
                    }
                }
                _ => out.odd = true,
            },
        }
    }
    command(&words, depth, &mut out);
    out
}

/// Programs that only read a here-document as data: a `>` or a program's name in it is text (tools.md section 5).
const DATA_READERS: &[&str] = &[
    "cat", "tee", "grep", "sed", "awk", "jq", "wc", "sort", "head", "tail", "patch", "mail", "python", "python3", "node", "deno", "bun", "perl", "ruby", "php",
    "psql", "mysql", "sqlite3", "bc", "curl", "xclip", "wl-copy",
];

/// Every program of the line is one that takes a here-document as data, or one that reads and prints: nothing in it runs text.
fn bodies_are_data(cmd: &str) -> bool {
    const PLAIN: &[&str] = &["cd", "echo", "printf", "mkdir", "ls", "true", "chmod", "set", "export", "read", "mapfile", "readarray"];
    super::programs::programs(cmd).iter().all(|p| !p.root && !p.unread_input && (DATA_READERS.contains(&p.name.as_str()) || super::shape::MESSAGES.contains(&p.name.as_str()) || PLAIN.contains(&p.name.as_str())))
}

/// A here-document's body: as data, only what bash itself runs in it (`$(...)`) counts; else plain text, fail closed (`body`).
fn here_body(text: &str, literal: bool, data: bool, depth: usize, out: &mut Scan) {
    if !data {
        out.merge(body(text));
    } else if !literal {
        out.merge(scan_at(&quoted(text), depth + 1));
    }
}

/// `text` as one double-quoted word: what bash expands in an unquoted here-document is what it expands in double quotes.
pub(super) fn quoted(text: &str) -> String {
    format!(": \"{}\"", text.replace('"', "\\\""))
}

fn writes_file(kind: Redir, target: &Word) -> bool {
    match kind {
        Redir::Input | Redir::HereString | Redir::Heredoc => false,
        Redir::DupOrOutput if !target.expand && (target.text == "-" || is_fd(&target.text)) => false,
        Redir::Output | Redir::Append | Redir::DupOrOutput => bad_target(&target.text, target.expand),
    }
}

fn is_fd(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
}

/// A target that would be overwritten or appended to: an absolute path that is not an
/// allowed device, or one built from a variable or a substitution.
fn bad_target(t: &str, expand: bool) -> bool {
    if expand {
        return true;
    }
    if ALLOWED.contains(&t) || t.strip_prefix("/dev/fd/").is_some_and(is_fd) {
        return false;
    }
    t.starts_with('/')
}

/// One simple command: its program may be root, and the nested command strings it runs
/// are scanned too.
fn command(words: &[Word], depth: usize, out: &mut Scan) {
    let Some(first) = words.first() else { return };
    if let Some(prog) = program(words).map(|k| &words[k]) {
        if is_root(&prog.text) {
            out.root = true;
        }
        // A quoted word with spaces used as a program (`watch "sudo x"`, `env -S "..."`):
        // its text is read as a command.
        if prog.quoted && prog.text.contains(char::is_whitespace) {
            out.merge(scan_at(&prog.text, depth + 1));
        }
    }
    // `-c` takes a command string only for a shell or a root program (`su -c`), not for `grep -c`.
    let shell = words.iter().any(|w| SHELLS.contains(&base(&w.text)));
    let root = program(words).is_some_and(|k| is_root(&words[k].text));
    for (j, w) in words.iter().enumerate() {
        let t = w.text.as_str();
        let c_flag = (root && t == "-c") || (shell && t.starts_with('-') && !t.starts_with("--") && t.contains('c'));
        if c_flag {
            if let Some(next) = words.get(j + 1) {
                out.merge(scan_at(&next.text, depth + 1));
            }
        }
        if t == "eval" && !w.quoted {
            out.odd = true;
            let rest: Vec<&str> = words[j + 1..].iter().map(|w| w.text.as_str()).collect();
            out.merge(scan_at(&rest.join(" "), depth + 1));
        }
        if matches!(t, "-exec" | "-execdir" | "-ok" | "-okdir") && base(&first.text) == "find" {
            let end = words[j + 1..].iter().position(|w| w.text == ";" || w.text == "+").map_or(words.len(), |n| j + 1 + n);
            command(&words[j + 1..end], depth + 1, out);
        }
    }
}

/// A here-document's body, as plain text (fail closed): any `>` followed by an absolute
/// or variable target counts as a file redirect, any word naming a root program as root.
fn body(text: &str) -> Scan {
    let c: Vec<char> = text.chars().collect();
    let mut out = Scan { root: body_root(text), ..Scan::default() };
    for i in (0..c.len()).filter(|&i| c[i] == '>') {
        let mut j = i + 1;
        while j < c.len() && matches!(c[j], '>' | '|') {
            j += 1;
        }
        if j < c.len() && c[j] == '&' {
            continue;
        }
        while j < c.len() && (c[j].is_whitespace() || c[j] == '"' || c[j] == '\'') {
            j += 1;
        }
        let word: String = c[j..].iter().take_while(|ch| !ch.is_whitespace() && !";|&)<>\"'".contains(**ch)).collect();
        if word.starts_with('$') || word.starts_with('`') || bad_target(&word, false) {
            out.file_redirect = true;
        }
    }
    out
}
