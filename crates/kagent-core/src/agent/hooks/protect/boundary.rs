//! The refusal of a command that reads a credential (token-guard.md section 2; security work): decided on the parsed line
//! (`safety::shape`), in every permission mode, with no card. What it does not see, and what stands behind it, is in the spec.

use std::path::{Path, PathBuf};

use super::{backup, credentials, default_folder, dirs, forms, resolve, Credential};
use crate::safety::shape::{line, variants, Cmd, Line, Role, Word};

mod pattern;
mod whole;

pub(crate) use pattern::{braces, glob};
pub(super) use pattern::{covers, patterns};
use pattern::{covers_credential, ends_as, tail, unresolved, ANY, GLOB};

/// Programs that show names, sizes or their own words, never what is in a file.
const NAMES_ONLY: &[&str] = &["ls", "stat", "test", "[", "[[", "du", "basename", "dirname", "realpath", "readlink", "tree", "exa", "eza", "cd", "pushd", "mkdir", "echo", "printf", "find", "notify-send"];
/// What to do instead, the end of every refusal: the model must not look for another way.
pub const INSTEAD: &str = "Do not try another way: use the tool for this, or ask the owner to do it in the app";

/// Why `command`, run in `cwd` (`None`: the conversation's folder), is refused for a credential it reads; `None` when it reads none.
pub fn credential_refusal(command: &str, cwd: Option<&str>) -> Option<String> {
    let list = credentials();
    let start = cwd.map(|c| resolve(c, &default_folder())).unwrap_or_else(default_folder);
    let mut texts = variants(command, &known_vars());
    // `${HOME%/}` and the like: the home folder, cut a little.
    static HOME: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\$\{HOME[^A-Za-z0-9_}][^}]*\}").expect("static"));
    if HOME.is_match(command) {
        texts.extend(variants(&HOME.replace_all(command, "$${HOME}"), &known_vars()));
    }
    texts.iter().find_map(|text| {
        let line = line(text);
        if line.deep {
            return Some("refused: commands stand inside commands here, too deep to be read before they run, so nobody can tell whether they read KAgent's credentials. Write the command without the nesting.".into());
        }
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
        let slots = slots(&line);
        line.cmds.iter().find_map(|c| hit(c, &line, &slots, &bases, &list)).map(|c| c.refusal())
    })
}

pub(super) fn known_vars() -> Vec<(&'static str, String)> {
    let (config, data) = dirs();
    let up = |p: &Path| p.parent().unwrap_or(p).display().to_string();
    // The working folder is every folder the line goes to (`bases`).
    let mut out = vec![("HOME", super::home().display().to_string()), ("PWD", ".".into()), ("OLDPWD", ".".into())];
    match std::env::var("KAGENT_HOME") {
        Ok(h) => out.push(("KAGENT_HOME", h)),
        Err(_) => out.extend([("XDG_CONFIG_HOME", up(&config)), ("XDG_DATA_HOME", up(&data))]),
    }
    out.extend(["CODEX_HOME", "USER"].into_iter().filter_map(|k| std::env::var(k).ok().map(|v| (k, v))));
    out
}

/// The folders a command makes the working folder of what follows: `cd`, `pushd`, `env -C`, `git -C`, `tar -C`, `make -C`.
fn folders_entered(c: &Cmd) -> Vec<String> {
    let words: Vec<String> = c.before.iter().chain(&c.args).map(shown).collect();
    let mut out = Vec::new();
    if matches!(c.name.as_str(), "cd" | "pushd") {
        out.push(c.args.iter().map(shown).find(|t| !t.starts_with('-')).unwrap_or_else(|| "~".into()));
    }
    for (i, w) in words.iter().enumerate() {
        if matches!(w.as_str(), "-C" | "--chdir" | "--directory") {
            out.extend(words.get(i + 1).map(|d| d.to_string()));
        } else if let Some(d) = w.strip_prefix("--chdir=").or_else(|| w.strip_prefix("--directory=")) {
            out.push(d.to_string());
        }
    }
    out
}

/// What stands for each name in a command of `xargs` or `parallel` (`{}`, or the text of `-I`).
fn slots(line: &Line) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if !line.fed {
        return out;
    }
    out.push("{}".into());
    for c in &line.cmds {
        let before: Vec<&str> = c.before.iter().map(|w| w.text.as_str()).collect();
        for (i, w) in before.iter().enumerate() {
            let slot = if *w == "-I" { before.get(i + 1).copied() } else { w.strip_prefix("-I").or_else(|| w.strip_prefix("--replace=")) };
            out.extend(slot.filter(|s| !s.is_empty()).map(String::from));
        }
    }
    out
}

fn hit(c: &Cmd, line: &Line, slots: &[String], bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    let shown = |w: &Word| slots.iter().fold(shown(w), |t, slot| t.replace(slot.as_str(), ANY));
    // A redirect opens the file whatever the program is.
    for w in c.reads.iter().chain(c.writes.iter().map(|(_, w)| w)) {
        if let Some(found) = pieces(&shown(w)).iter().find_map(|p| names(p, bases, list)) {
            return Some(found);
        }
    }
    if backup::only_shows(c) {
        return None;
    }
    let runs_found = c.name == "find" && c.args.iter().any(|w| matches!(w.text.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir" | "-fprint" | "-files0-from"));
    let role = role(c);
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
            if let Some(found) = in_text(text, role, bases, list) {
                return Some(found);
            }
        }
        for w in &c.before {
            if let Some(found) = in_text(&shown(w), Role::Other, bases, list) {
                return Some(found);
            }
        }
    }
    if role == Role::Code {
        if let Some(found) = c.inputs.iter().find_map(|t| in_text(t, Role::Code, bases, list)) {
            return Some(found);
        }
    }
    if let Some(found) = whole::taken(c, line, &texts, grep.then_some(search), bases, list) {
        return Some(found);
    }
    // A waiting capture in a folder of the memory read as a whole.
    if !names_only {
        return texts.iter().find_map(|t| whole::holds_capture(t, bases));
    }
    None
}

/// The role of a command here: the program of `awk` is code that opens files too.
fn role(c: &Cmd) -> Role {
    if matches!(c.name.as_str(), "awk" | "gawk" | "mawk" | "nawk") { Role::Code } else { c.role() }
}

/// A word with what is built at run time (`$x`, `$(...)`) as a wildcard (`ANY`), and an ANSI-C quoted one decoded.
fn shown(w: &Word) -> String {
    let mut t = if w.ansi { decode(&w.text) } else { w.text.clone() };
    if w.expand {
        for built in ["$(...)", "${...}", "`...`", "<(...)", "$"] {
            t = t.replace(built, ANY);
        }
    }
    t
}

/// The escapes of `$'...'`: `\xHH`, `\NNN`, `\uHHHH`.
pub(crate) fn decode(t: &str) -> String {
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
    let code = role == Role::Code;
    // In code a path is put together from anything: its end says enough (`os.environ['HOME'] + '/.config/kagent/token'`).
    if let Some(found) = text.split(cut).filter(|w| w.contains('/') || w.contains('.') || !code).flat_map(pieces).find_map(|p| names(&p, bases, list).or_else(|| code.then(|| tail(&p, list, 2)).flatten())) {
        return Some(found);
    }
    code.then(|| in_code(text, bases, list)).flatten()
}

/// Code that puts the path together: neighbouring string literals joined (`Path.home() / ".config" / "kagent" / "token"`), or the config
/// folder and the name of a credential in one text, or the folder alone, which is then listed or joined with a name nobody sees here.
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
                let joined = lits[i..i + n].join(sep);
                if let Some(found) = names(&joined, &from, list).or_else(|| tail(&joined, list, 3)) {
                    return Some(found);
                }
            }
        }
    }
    let is_folder = |l: &str, dir: &Path| !l.trim_matches('/').is_empty() && (from.iter().any(|b| resolve(l.trim_end_matches('/'), b) == dir) || ends_as(l, dir, 2));
    let word = |name: &str| text.split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '-' || c == '_')).any(|w| w == name);
    // A file of its own right after the folder (`os.path.join(config, 'settings.json')`) says what is read.
    let named_next = |i: usize| lits.get(i + 1).is_some_and(|n| n.contains('.') && !n.contains(GLOB) && !n.contains('/'));
    list.iter()
        .filter(|c| !c.folder)
        .find(|c| {
            let (Some(dir), Some(name)) = (c.path.parent(), c.path.file_name().and_then(|n| n.to_str())) else { return false };
            lits.iter().enumerate().any(|(i, l)| is_folder(l, dir) && (word(name) || !named_next(i)))
        })
        .cloned()
}

/// What of one word can be a path: the word, what follows `=`, `@`, `:` or `,` in it, and the part from its first `/` or `~`.
fn pieces(word: &str) -> Vec<String> {
    let mut out = vec![word.to_string()];
    for (i, _) in word.match_indices(['=', '@', ':', ',']) {
        out.push(word[i + 1..].to_string());
    }
    out.extend(word.split(['=', '@', ',']).map(String::from));
    // `file://host/path`, with `%65` for a letter.
    if let Some(rest) = word.find("file:").map(|i| &word[i + 5..]) {
        let path = rest.strip_prefix("//").and_then(|r| r.find('/').map(|i| &r[i..])).unwrap_or(rest);
        out.push(percent(path));
    }
    if let Some(i) = word.find(['/', '~']).filter(|i| *i > 0) {
        out.push(word[i..].to_string());
    }
    out.retain(|p| !p.is_empty());
    out.dedup();
    out
}

/// `%65` as `e`.
fn percent(text: &str) -> String {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new("%([0-9A-Fa-f]{2})").expect("static"));
    RE.replace_all(text, |c: &regex::Captures| u8::from_str_radix(&c[1], 16).map(|b| (b as char).to_string()).unwrap_or_default()).into_owned()
}

/// The credential `text` names from one of `bases`, as written, through the links that exist, or by a wildcard.
fn names(text: &str, bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    // The working folder and the one before it, written another way.
    let text = ["~+/", "~-/", "/proc/self/cwd/"].iter().find_map(|p| text.strip_prefix(p)).unwrap_or(text);
    braces(text).iter().find_map(|t| {
        if unresolved(t) {
            if let Some(found) = tail(t, list, 2) {
                return Some(found);
            }
        }
        // `$DIR/token` with an unknown folder names nothing here.
        if t.starts_with(ANY) && t.contains('/') {
            return None;
        }
        bases.iter().find_map(|b| {
            if t.contains(GLOB) || b.to_string_lossy().contains(GLOB) {
                let listed = patterns(t, b).iter().find_map(|p| list.iter().find(|c| covers_credential(p, c)).cloned());
                return listed.or_else(|| backup::covered(t, b).map(|p| backup::credential(&p)));
            }
            let at = forms(t, b);
            list.iter().find(|c| at.iter().any(|p| c.holds(p))).cloned().or_else(|| at.iter().any(|p| super::is_waiting(p)).then(|| Credential::capture(&at[0]))).or_else(|| at.iter().find(|p| backup::is_backup(p)).map(|p| backup::credential(p)))
        })
    })
}

#[cfg(test)]
#[path = "boundary_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "boundary_more_tests.rs"]
mod more_tests;
