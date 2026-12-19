//! Root in the command text (tools.md section 5): which word of a simple command is the
//! program that runs, past keywords, variable assignments and prefixes such as `env`,
//! `nohup` or `xargs`, and whether it is a root program. Fail closed: a prefix's options
//! are skipped generously, so the word after them is checked rather than missed.

use super::lex::Word;

/// Programs that run another program as root (or as another user: `su`).
const ROOT: &[&str] = &["sudo", "sudoedit", "doas", "pkexec", "run0", "su"];

/// Reserved words after which a command starts.
const KEYWORDS: &[&str] = &["if", "then", "do", "else", "elif", "while", "until", "!", "{", "}", "fi", "done", "esac"];

/// Prefixes that run the program after them, with the options of each that take a value.
const PREFIXES: &[(&str, &[&str])] = &[
    ("env", &["-u", "--unset", "-C", "--chdir"]),
    ("nice", &["-n", "--adjustment"]),
    ("nohup", &[]),
    ("time", &["-f", "--format", "-o", "--output"]),
    ("exec", &["-a"]),
    ("xargs", &["-I", "-n", "-P", "-d", "-a", "-L", "-s", "-E", "--max-args", "--max-procs", "--delimiter", "--arg-file", "--max-lines", "--max-chars"]),
    ("command", &[]),
    ("builtin", &[]),
    ("stdbuf", &["-i", "-o", "-e"]),
    ("timeout", &["-s", "--signal", "-k", "--kill-after"]),
    ("ionice", &["-c", "-n", "-p", "-P", "-u", "--class", "--classdata"]),
    ("chrt", &["-T", "-P", "-D"]),
    ("taskset", &[]),
    ("setsid", &[]),
    ("watch", &["-n", "--interval"]),
];

pub fn base(t: &str) -> &str {
    t.rsplit('/').next().unwrap_or(t)
}

/// A prefix that runs the program after it (`timeout`, `nice`, `env`...).
pub fn is_prefix(t: &str) -> bool {
    PREFIXES.iter().any(|(p, _)| *p == base(t))
}

pub fn is_root(t: &str) -> bool {
    ROOT.contains(&base(t))
}

fn is_assignment(t: &str) -> bool {
    let Some(eq) = t.find('=') else { return false };
    let name = t[..eq].strip_suffix('+').unwrap_or(&t[..eq]);
    name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The index of the word that is the program of this simple command, if any.
pub fn program(words: &[Word]) -> Option<usize> {
    let mut k = 0;
    loop {
        let w = words.get(k)?;
        let t = w.text.as_str();
        if !w.quoted && KEYWORDS.contains(&t) {
            k += 1;
        } else if !w.quoted && t == "function" {
            k += 2;
        } else if is_assignment(t) {
            k += 1;
        } else if let Some((name, values)) = PREFIXES.iter().find(|(p, _)| *p == base(t)) {
            k = skip_options(name, values, words, k + 1);
        } else {
            return Some(k);
        }
    }
}

/// Past a prefix's options (and its duration, priority or mask) to its program.
fn skip_options(prefix: &str, values: &[&str], words: &[Word], mut k: usize) -> usize {
    let mut positional = usize::from(matches!(prefix, "timeout" | "chrt" | "taskset"));
    while let Some(w) = words.get(k) {
        let t = w.text.as_str();
        if t == "--" {
            return k + 1;
        }
        if t.starts_with('-') && t.len() > 1 {
            k += if values.contains(&t) { 2 } else { 1 };
        } else if prefix == "env" && is_assignment(t) {
            k += 1;
        } else if positional > 0 {
            positional -= 1;
            k += 1;
        } else {
            break;
        }
    }
    k
}

/// A here-document's body (fail closed): any word in it that names a root program.
pub fn body_root(text: &str) -> bool {
    text.split(|c: char| c.is_whitespace() || ";|&(){}`$\"'\\".contains(c)).any(is_root)
}
