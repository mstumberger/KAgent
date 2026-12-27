//! The refusal of a command that reads a credential (token-guard.md section 2; security work): decided on the parsed line
//! (`safety::shape`), in every permission mode, with no card. What it does not see, and what stands behind it, is in the spec.

use std::path::{Component, Path, PathBuf};

use super::{cd_target_word, credentials, default_folder, dirs, forms, resolve, waiting_captures, Credential};
use crate::safety::shape::{line, variants, Cmd, Line, Role};

/// Programs that show names, sizes or their own words, never what is in a file.
const NAMES_ONLY: &[&str] = &["ls", "stat", "test", "[", "[[", "du", "basename", "dirname", "realpath", "readlink", "tree", "exa", "eza", "cd", "pushd", "mkdir", "echo", "printf", "find", "notify-send"];
/// Programs that take whole folders, or make another way into one.
const FOLDERS: &[&str] = &[
    "grep", "egrep", "fgrep", "rg", "ag", "ack", "tar", "zip", "7z", "7za", "cp", "rsync", "scp", "sftp", "mv", "ln", "mount", "bindfs", "diff", "cpio", "rclone", "restic", "borg", "install",
];

/// What to do instead, the end of every refusal: the model must not look for another way.
pub const INSTEAD: &str = "Do not try another way: use the tool for this, or ask the owner to do it in the app";

/// Why `command`, run in `cwd` (`None`: the conversation's folder), is refused for a credential it reads; `None` when it reads none.
pub fn credential_refusal(command: &str, cwd: Option<&str>) -> Option<String> {
    let list = credentials();
    let start = cwd.map(|c| resolve(c, &default_folder())).unwrap_or_else(default_folder);
    variants(command, &known_vars()).iter().find_map(|text| {
        let line = line(text);
        // Every folder the line goes to counts for every relative name: a `cd` in a subshell does not hide where the rest runs.
        let mut bases = vec![start.clone()];
        for c in line.cmds.iter() {
            for dir in folders_entered(c) {
                let next: Vec<PathBuf> = bases.iter().map(|b| resolve(&dir, b)).collect();
                for n in next {
                    if !bases.contains(&n) && bases.len() < 16 {
                        bases.push(n);
                    }
                }
            }
        }
        line.cmds.iter().find_map(|c| hit(c, &line, &bases, &list))
    })
    .map(|c| c.refusal())
}

fn known_vars() -> Vec<(&'static str, String)> {
    let (config, data) = dirs();
    let up = |p: &Path| p.parent().unwrap_or(p).display().to_string();
    let mut out = vec![("HOME", super::home().display().to_string())];
    match std::env::var("KAGENT_HOME") {
        Ok(h) => out.push(("KAGENT_HOME", h)),
        Err(_) => out.extend([("XDG_CONFIG_HOME", up(&config)), ("XDG_DATA_HOME", up(&data))]),
    }
    out.extend(["CODEX_HOME", "USER"].into_iter().filter_map(|k| std::env::var(k).ok().map(|v| (k, v))));
    out
}

/// The folders a command makes the working folder of what follows: `cd`, `pushd`, `env -C`, `git -C`, `tar -C`, `make -C`.
fn folders_entered(c: &Cmd) -> Vec<String> {
    let mut out: Vec<String> = cd_target_word(c).into_iter().collect();
    let words: Vec<&str> = c.before.iter().chain(&c.args).map(|w| w.text.as_str()).collect();
    for (i, w) in words.iter().enumerate() {
        if matches!(*w, "-C" | "--chdir" | "--directory") {
            out.extend(words.get(i + 1).map(|d| d.to_string()));
        } else if let Some(d) = w.strip_prefix("--chdir=").or_else(|| w.strip_prefix("--directory=")) {
            out.push(d.to_string());
        }
    }
    out
}

fn hit(c: &Cmd, line: &Line, bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    // A redirect opens the file whatever the program is.
    for w in c.reads.iter().chain(c.writes.iter().map(|(_, w)| w)) {
        if let Some(found) = pieces(&shown(w)).iter().find_map(|p| names(p, bases, list)) {
            return Some(found);
        }
    }
    let runs_found = c.name == "find" && c.args.iter().any(|w| matches!(w.text.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir" | "-fprint" | "-files0-from"));
    // Names only, unless another command takes them: `cat $(ls x)`, `echo x | xargs cat`.
    let names_only = NAMES_ONLY.contains(&c.name.as_str()) && !c.sub && !line.fed && !runs_found;
    let grep = matches!(c.name.as_str(), "grep" | "egrep" | "fgrep" | "rg" | "ag");
    let texts: Vec<String> = c.args.iter().map(shown).collect();
    let search = if grep { crate::safety::searched_paths(&c.name, &texts) } else { Vec::new() };
    if !names_only {
        for (i, text) in texts.iter().enumerate() {
            // The pattern of a search is a text, not a file.
            if grep && !line.fed && !text.starts_with('-') && !search.contains(text) && !(i > 0 && matches!(texts[i - 1].as_str(), "-f" | "--file")) {
                continue;
            }
            if c.prose(i) && !line.fed && (c.role() != Role::Prose || text.contains(char::is_whitespace)) {
                // A message or a printed text; a file name with a space in it is still one name.
                match names(text, bases, list).filter(|_| c.role() == Role::Prose) {
                    Some(found) => return Some(found),
                    None => continue,
                }
            }
            if let Some(found) = in_text(text, c.role(), bases, list) {
                return Some(found);
            }
        }
        for w in &c.before {
            if let Some(found) = in_text(&shown(w), Role::Other, bases, list) {
                return Some(found);
            }
        }
    }
    if c.role() == Role::Code {
        if let Some(found) = c.inputs.iter().find_map(|t| in_text(t, Role::Code, bases, list)) {
            return Some(found);
        }
    }
    // The folder itself, for a program that takes folders whole; with no folder named a search reads the working folder.
    if FOLDERS.contains(&c.name.as_str()) || runs_found || line.fed && NAMES_ONLY.contains(&c.name.as_str()) {
        let named: Vec<String> = if grep {
            search
        } else if INTO.contains(&c.name.as_str()) {
            sources(&texts)
        } else { texts.iter().filter(|t| !t.starts_with('-')).cloned().chain([".".to_string()].into_iter().filter(|_| c.name == "find")).collect() };
        if let Some(found) = named.iter().find_map(|t| holds(t, bases, list)) {
            return Some(found);
        }
    }
    if c.name == "find" && (runs_found || line.fed) {
        if let Some(found) = found_by_name(&texts, bases, list) {
            return Some(found);
        }
    }
    // A waiting capture in a folder of the memory read as a whole.
    if !names_only {
        return texts.iter().find_map(|t| holds_capture(t, bases));
    }
    None
}

/// Copying programs whose last operand is where the copy goes.
const INTO: &[&str] = &["cp", "mv", "ln", "rsync", "scp", "install"];

/// What a copying program reads: its operands without the target.
fn sources(texts: &[String]) -> Vec<String> {
    let into = texts.iter().position(|t| t == "-t" || t == "--target-directory").map(|i| i + 1);
    let mut out: Vec<String> = texts.iter().enumerate().filter(|(i, t)| Some(*i) != into && !t.starts_with('-')).map(|(_, t)| t.clone()).collect();
    if into.is_none() && !texts.iter().any(|t| t.starts_with("--target-directory=")) && out.len() > 1 {
        out.pop();
    }
    out
}

/// `find ~ -name token -exec cat {} +`: a credential under one of its folders whose name the pattern gives (a bare `*.json` does not).
fn found_by_name(texts: &[String], bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    let roots: Vec<PathBuf> = texts.iter().take_while(|t| !t.starts_with('-')).flat_map(|t| bases.iter().flat_map(move |b| forms(t, b))).collect();
    let patterns: Vec<Vec<char>> = texts.windows(2).filter(|w| matches!(w[0].as_str(), "-name" | "-iname" | "-path" | "-wholename")).map(|w| w[1].chars().collect()).filter(|p: &Vec<char>| p.first() != Some(&'*') || p.get(1) != Some(&'.')).collect();
    list.iter()
        .find(|c| {
            let whole: Vec<char> = c.path.to_string_lossy().chars().collect();
            let name: Vec<char> = c.path.file_name().unwrap_or_default().to_string_lossy().chars().collect();
            roots.iter().any(|r| c.path.starts_with(r)) && patterns.iter().any(|p| p.iter().filter(|ch| ch.is_alphanumeric()).count() >= 3 && (glob(p, &name) || glob(p, &whole)))
        })
        .cloned()
}

/// A word with what is built at run time (`$x`, `$(...)`) as a wildcard (`ANY`), and an ANSI-C quoted one decoded.
fn shown(w: &crate::safety::shape::Word) -> String {
    let mut t = if w.ansi { decode(&w.text) } else { w.text.clone() };
    if w.expand {
        for built in ["$(...)", "${...}", "`...`", "<(...)", "$"] {
            t = t.replace(built, ANY);
        }
    }
    t
}

/// The escapes of `$'...'`: `\xHH`, `\NNN`, `\uHHHH`.
fn decode(t: &str) -> String {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\\(?:x([0-9A-Fa-f]{1,2})|[uU]([0-9A-Fa-f]{1,8})|([0-7]{1,3}))").expect("static"));
    RE.replace_all(t, |c: &regex::Captures| {
        let n = c.get(1).or(c.get(2)).map(|m| u32::from_str_radix(m.as_str(), 16)).or_else(|| c.get(3).map(|m| u32::from_str_radix(m.as_str(), 8)));
        n.and_then(Result::ok).and_then(char::from_u32).map(String::from).unwrap_or_default()
    })
    .into_owned()
}

fn in_text(text: &str, role: Role, bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    if let Some(found) = pieces(text).iter().find_map(|p| names(p, bases, list)) {
        return Some(found);
    }
    if role != Role::Code && !text.contains(char::is_whitespace) {
        return None;
    }
    // A longer text, or code: every word of it, past quotes and brackets.
    let cut = |c: char| c.is_whitespace() || "()[]{}\"'`;,|&<>".contains(c);
    if let Some(found) = text.split(cut).filter(|w| w.contains('/') || w.contains('.') || role != Role::Code).flat_map(pieces).find_map(|p| names(&p, bases, list)) {
        return Some(found);
    }
    (role == Role::Code).then(|| in_code(text, bases, list)).flatten()
}

/// Code that puts the path together: neighbouring string literals joined (`Path.home() / ".config" / "kagent" / "token"`), or the config
/// folder and the name of a credential in one text.
fn in_code(text: &str, bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r#""([^"\n]*)"|'([^'\n]*)'"#).expect("static"));
    let lits: Vec<&str> = RE.captures_iter(text).filter_map(|c| c.get(1).or(c.get(2))).map(|m| m.as_str()).collect();
    if let Some(found) = lits.iter().find_map(|l| names(l, bases, list)) {
        return Some(found);
    }
    let mut from = bases.to_vec();
    from.push(super::home());
    for i in 0..lits.len() {
        for n in 2..=6usize.min(lits.len() - i) {
            for sep in ["/", ""] {
                if let Some(found) = names(&lits[i..i + n].join(sep), &from, list) {
                    return Some(found);
                }
            }
        }
    }
    let (config, _) = dirs();
    let at_config = lits.iter().any(|l| from.iter().any(|b| resolve(l.trim_end_matches('/'), b) == config));
    let word = |name: &str| text.split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '-' || c == '_')).any(|w| w == name);
    at_config.then(|| list.iter().find(|c| c.path.parent() == Some(config.as_path()) && c.path.file_name().and_then(|n| n.to_str()).is_some_and(word)).cloned()).flatten()
}

/// What of one word can be a path: the word, what follows `=`, `@`, `:` or `,` in it, and the part from its first `/` or `~`.
fn pieces(word: &str) -> Vec<String> {
    let mut out = vec![word.to_string()];
    for (i, _) in word.match_indices(['=', '@', ':', ',']) {
        out.push(word[i + 1..].to_string());
    }
    out.extend(word.split(['=', '@', ',']).map(String::from));
    if let Some(i) = word.find(['/', '~']).filter(|i| *i > 0) {
        out.push(word[i..].to_string());
    }
    out.retain(|p| !p.is_empty());
    out.dedup();
    out
}

/// `a{b,c}d` as `abd` and `acd` (at most 64 texts).
fn braces(text: &str) -> Vec<String> {
    let mut out = vec![text.to_string()];
    for _ in 0..4 {
        let mut next = Vec::new();
        for t in &out {
            let open = t.rfind('{');
            match open.and_then(|o| t[o..].find('}').map(|c| (o, o + c))).filter(|(o, c)| t[*o..*c].contains(',')) {
                Some((o, c)) => next.extend(t[o + 1..c].split(',').map(|part| format!("{}{part}{}", &t[..o], &t[c + 1..]))),
                None => next.push(t.clone()),
            }
        }
        next.truncate(64);
        out = next;
    }
    out
}

const GLOB: [char; 4] = ['*', '?', '[', '\u{1}'];
/// Stands for what is built at run time: as `*`, and for a hidden name too.
const ANY: &str = "\u{1}";

/// The credential `text` names from one of `bases`, as written, through the links that exist, or by a wildcard.
fn names(text: &str, bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    // `$DIR/token` with an unknown folder names nothing here.
    if text.starts_with(ANY) && text.contains('/') {
        return None;
    }
    braces(text).iter().find_map(|t| {
        bases.iter().find_map(|b| {
            if t.contains(GLOB) {
                return patterns(t, b).iter().find_map(|p| list.iter().find(|c| covers(p, &c.path)).cloned());
            }
            let at = forms(t, b);
            list.iter().find(|c| at.contains(&c.path)).cloned().or_else(|| at.iter().any(|p| super::is_waiting(p)).then(|| Credential::capture(&at[0])))
        })
    })
}

/// A pattern as an absolute path, also with the links before its first wildcard followed.
pub(super) fn patterns(text: &str, base: &Path) -> Vec<PathBuf> {
    let written = resolve(text, base);
    let mut out = vec![written.clone()];
    let fixed: PathBuf = written.components().take_while(|c| !c.as_os_str().to_string_lossy().contains(GLOB)).collect();
    if let (Ok(real), Ok(rest)) = (std::fs::canonicalize(&fixed), written.strip_prefix(&fixed)) {
        out.push(real.join(rest));
    }
    out
}

pub(super) fn covers(pattern: &Path, path: &Path) -> bool {
    let (a, b): (Vec<Component>, Vec<Component>) = (pattern.components().collect(), path.components().collect());
    // `**` stands for any number of folders.
    if a.iter().any(|c| c.as_os_str() == "**") {
        let head = a.iter().take_while(|c| c.as_os_str() != "**").count();
        return a.len() <= b.len() + 1 && a[..head].iter().zip(&b).all(|(p, n)| part(p, n)) && a.last().zip(b.last()).is_some_and(|(p, n)| part(p, n));
    }
    a.len() == b.len() && a.iter().zip(&b).all(|(p, n)| part(p, n))
}

fn part(pattern: &Component, name: &Component) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.as_os_str().to_string_lossy().chars().collect(), name.as_os_str().to_string_lossy().chars().collect());
    // A wildcard of the shell does not match a hidden name.
    !(n.first() == Some(&'.') && matches!(p.first(), Some('*' | '?' | '['))) && glob(&p, &n)
}

/// One name against one pattern; a `[...]` counts as any character (more is covered, never less).
fn glob(p: &[char], n: &[char]) -> bool {
    match p.first() {
        None => n.is_empty(),
        Some('*' | '\u{1}') => (0..=n.len()).any(|i| glob(&p[1..], &n[i..])),
        Some('?') => !n.is_empty() && glob(&p[1..], &n[1..]),
        Some('[') if p.contains(&']') => {
            let end = p.iter().skip(2).position(|c| *c == ']').map_or(p.len(), |i| i + 3);
            !n.is_empty() && glob(&p[end.min(p.len())..], &n[1..])
        }
        Some(c) => n.first() == Some(c) && glob(&p[1..], &n[1..]),
    }
}

/// A credential that lies directly in the folder `text` names.
fn holds(text: &str, bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    braces(text).iter().find_map(|t| {
        bases.iter().find_map(|b| {
            let folders = if t.contains(GLOB) { patterns(t, b) } else { forms(t, b) };
            list.iter().find(|c| c.path.parent().is_some_and(|dir| folders.iter().any(|f| if t.contains(GLOB) { covers(f, dir) } else { f == dir }))).cloned()
        })
    })
}

fn holds_capture(text: &str, bases: &[PathBuf]) -> Option<Credential> {
    let memory = super::memory_folder();
    let globbed = text.contains(GLOB);
    let named: Vec<PathBuf> = bases.iter().flat_map(|b| if globbed { patterns(text, b) } else { forms(text, b) }).filter(|p| globbed || p.starts_with(&memory)).collect();
    if named.is_empty() || !memory.is_dir() {
        return None;
    }
    let waiting = waiting_captures(&memory);
    waiting.iter().find(|f| f.ancestors().take_while(|a| a.starts_with(&memory)).any(|a| named.iter().any(|n| if globbed { covers(n, a) } else { n == a }))).map(|f| Credential::capture(f))
}

#[cfg(test)]
#[path = "boundary_tests.rs"]
mod tests;
