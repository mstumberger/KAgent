//! Whether everything a shell command loses is inside the project folder (full-control.md section 2.1). The commands are the ones
//! `safety::shape` reads, so a command in the text of `bash -c`, a here-document for a shell, `eval`, `find -exec` or `$(...)` is
//! judged like one that stands on the line itself. What cannot be judged (a name built when it runs, a remote shell, a text that is
//! not readable first) is not inside, and asks.

use std::path::{Path, PathBuf};

use super::{inside, inside_or_scratch};
use crate::agent::hooks::protect;
use crate::safety::handed::{git_setting, is_runner};
use crate::safety::loss::{forces_push, mentioned, writes_nothing};
use crate::safety::shape::{line, settled, Cmd, Line, Role, Word};
use crate::safety::{is_root, is_shell};

/// Programs whose destructive action is not files under the working folder: killing
/// processes, powering off, removing packages, writing to a disk, or running as root.
/// A line that runs one of these is never confined.
const NEVER_CONFINED: [&str; 16] = [
    "sudo", "kill", "pkill", "killall", "xkill", "reboot", "poweroff", "shutdown", "halt", "systemctl", "loginctl", "apt",
    "apt-get", "dnf", "pacman", "dd",
];

/// Programs that change files by name: their operands and redirects must stay inside.
const FILE_CHANGERS: [&str; 12] = ["rm", "rmdir", "shred", "unlink", "wipefs", "truncate", "tee", "ln", "mv", "cp", "sqlite3", "install"];

/// Programs that set variables from what they read: a variable of the line is then not what the line says.
const READERS: [&str; 3] = ["read", "mapfile", "readarray"];

/// A folder nobody knows before the line runs: no relative name in it is inside.
const UNKNOWN: &str = "/";

/// Whether a destructive shell command touches nothing outside `project`. A `cd` is followed, in the text it stands in. A part that
/// changes nothing (a build, running the built binary) is inside. A line that kills, powers off, removes packages, writes to a disk
/// or runs as root never is.
pub fn command_inside(command: &str, cwd: Option<&str>, project: &Path) -> bool {
    // What the scanner cannot read surely, or a shell that runs what nobody can read first.
    if crate::safety::odd(command) || crate::safety::programs(command).iter().any(|p| p.root || p.name.is_empty() || p.name.contains(['$', '`']) || p.unread_input) {
        return false;
    }
    // A remote or contained shell that runs what the line prints: none of it is in the project.
    if crate::safety::programs(command).iter().any(|p| p.piped && is_runner(&p.name, &p.args)) && !mentioned(command).is_empty() {
        return false;
    }
    let Some(texts) = settled(&here(command), &[("HOME", protect::home().to_string_lossy().to_string())]) else { return false };
    let placed = texts.iter().any(|t| t != command);
    texts.iter().all(|text| {
        let l = line(text);
        !l.deep && !(placed && l.cmds.iter().any(|c| READERS.contains(&c.name.as_str()))) && line_inside(&l, protect::base(cwd), project)
    })
}

/// `$PWD/x` as `./x`: the folder the line is in at that place. Only where the path starts with it and nothing in the line sets it.
fn here(command: &str) -> String {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r#"(^|[\s=;&|(])("?)\$(?:PWD|\{PWD\})("?)/"#).expect("static"));
    if command.replace("$PWD", "").replace("${PWD}", "").contains("PWD") {
        return command.to_string();
    }
    RE.replace_all(command, "${1}${2}.${3}/").into_owned()
}

fn line_inside(l: &Line, start: PathBuf, project: &Path) -> bool {
    // The folders each text of the line may be in: more than one when a `cd` may not move the commands after it (a subshell, a pipe).
    let mut at: Vec<Option<Vec<PathBuf>>> = vec![None; l.texts.len()];
    for (i, c) in l.cmds.iter().enumerate() {
        let here = folders(c.text, l, &mut at, &start);
        if matches!(c.name.as_str(), "cd" | "pushd" | "popd") {
            let mut to: Vec<PathBuf> = here.iter().map(|b| cd_to(c, b)).collect();
            if l.texts[c.text].forks {
                to.extend(here);
            }
            at[c.text] = Some(to);
            continue;
        }
        let before = l.cmds[..i].iter().rev().find(|b| b.text == c.text);
        if !here.iter().all(|base| cmd_inside(c, before, base, project)) {
            return false;
        }
    }
    true
}

/// The folders text `id` is in now: a text starts where the one around it is.
fn folders(id: usize, l: &Line, at: &mut Vec<Option<Vec<PathBuf>>>, start: &Path) -> Vec<PathBuf> {
    if at[id].is_none() {
        at[id] = Some(match l.texts[id].parent {
            Some(parent) => folders(parent, l, at, start),
            None => vec![start.to_path_buf()],
        });
    }
    at[id].clone().unwrap_or_default()
}

fn cd_to(c: &Cmd, base: &Path) -> PathBuf {
    match c.args.iter().find(|w| !matches!(w.text.as_str(), "-P" | "-L" | "-e" | "--")) {
        None if c.name == "cd" => protect::home(),
        Some(w) if known(w) && !w.text.starts_with(['-', '+']) => protect::resolve(&w.text, base),
        _ => PathBuf::from(UNKNOWN),
    }
}

/// Whether the word names its files before it runs: no variable or `$(...)` (the lexer leaves a `$` of one in the text of a nested
/// command), no other user's home, no `..` behind a wildcard, no path in braces.
fn known(w: &Word) -> bool {
    let t = w.text.as_str();
    let after = |c: [char; 3]| t.find(c).map(|i| &t[i..]).unwrap_or("");
    !w.expand
        && !w.ansi
        && !t.contains(['$', '`'])
        && !(t.starts_with('~') && t != "~" && !t.starts_with("~/"))
        && !after(['*', '?', '[']).split('/').any(|p| p == "..")
        && !(t.contains(',') && after(['{', '{', '{']).contains(['/', '~']))
}

fn operand(w: &Word, base: &Path, project: &Path) -> bool {
    known(w) && inside(&w.text, base, project)
}

/// Whether what one command loses is inside; `before` is the command before it in the same text.
fn cmd_inside(c: &Cmd, before: Option<&Cmd>, base: &Path, project: &Path) -> bool {
    let name = c.name.as_str();
    if NEVER_CONFINED.contains(&name) || name.starts_with("mkfs") || c.before.iter().any(|w| is_root(&w.text)) {
        return false;
    }
    // `env -C DIR`: the command starts somewhere else.
    if c.before.iter().any(|w| w.text.starts_with("-C") || w.text.starts_with("--chdir")) {
        return false;
    }
    if c.writes.iter().any(|(kind, w)| !writes_nothing(*kind, w) && !(known(w) && inside_or_scratch(&w.text, base, project))) {
        return false;
    }
    if FILE_CHANGERS.contains(&name) || (name == "sed" && sed_in_place(c)) {
        let mut files = operands(&c.args);
        // The script of `sed` comes first, and a `$` in it is the end of a line, not a variable.
        if name == "sed" && !files.is_empty() && !c.args.iter().any(|a| a.text.starts_with("-e") || a.text.starts_with("-f") || a.text.starts_with("--")) {
            let script = files.remove(0);
            if script.expand || !inside(&script.text, base, project) {
                return false;
            }
        }
        return files.iter().all(|w| operand(w, base, project)) && names_from_inside(c, before, base, project);
    }
    match name {
        "find" => find_inside(c, base, project),
        // A forced push rewrites the remote, and a command in a setting runs anywhere.
        "git" if forces_push(&texts_of(c)) || !git_setting(c).is_empty() => false,
        "git" => !git_loses(c) || git_folders(c).all(|w| w.is_some_and(|w| operand(&w, base, project))) && inside("", base, project),
        _ => !hides_a_danger(c),
    }
}

/// The file operands: the words that are no option, and the value of `--option=value`.
fn operands(args: &[Word]) -> Vec<Word> {
    let value = |w: &Word| w.text.split_once('=').filter(|(o, _)| o.starts_with("--")).map(|(_, v)| Word { text: v.to_string(), ..w.clone() });
    args.iter().filter_map(|w| if w.text.starts_with('-') { value(w) } else { Some(w.clone()) }).collect()
}

/// `find ... | xargs rm`: the names are under the folders `find` searched. Any other list of names cannot be read first.
fn names_from_inside(c: &Cmd, before: Option<&Cmd>, base: &Path, project: &Path) -> bool {
    if !c.before.iter().any(|w| w.text.rsplit('/').next() == Some("xargs")) {
        return true;
    }
    c.reads.is_empty() && c.inputs.is_empty() && before.is_some_and(|b| b.name == "find" && !b.args.iter().any(|w| w.text.starts_with("-printf") || w.text.starts_with("-fprint")) && find_inside(b, base, project) && roots(b).iter().all(|w| operand(w, base, project)) && inside("", base, project))
}

fn sed_in_place(c: &Cmd) -> bool {
    c.args.iter().any(|a| a.text.starts_with("--in-place") || (a.text.starts_with('-') && !a.text.starts_with("--") && a.text.contains('i')))
}

/// The folders a `find` searches.
fn roots(c: &Cmd) -> Vec<&Word> {
    c.args.iter().skip_while(|w| matches!(w.text.as_str(), "-H" | "-L" | "-P")).take_while(|w| !w.text.starts_with(['-', '!'])).collect()
}

/// `find` with `-delete` or `-exec`: it works under its folders, and a command it runs is judged by itself, `{}` being one of them.
fn find_inside(c: &Cmd, base: &Path, project: &Path) -> bool {
    let is_run = |w: &Word| matches!(w.text.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir");
    let changes = c.args.iter().any(|w| is_run(w) || w.text == "-delete" || w.text.starts_with("-fprint") || w.text == "-fls");
    if !changes {
        return true;
    }
    if c.args.iter().any(|w| w.text.starts_with("-fprint") || w.text == "-fls") {
        return false;
    }
    let roots = roots(c);
    let under = if roots.is_empty() { inside("", base, project) } else { roots.iter().all(|w| operand(w, base, project)) };
    let runs = c.args.iter().enumerate().filter(|(_, w)| is_run(w)).all(|(i, _)| {
        let words: Vec<Word> = c.args[i + 1..].iter().take_while(|w| w.text != ";" && w.text != "+").filter(|w| w.text != "{}").cloned().collect();
        let Some((program, args)) = words.split_first() else { return false };
        let run = Cmd { name: program.text.rsplit('/').next().unwrap_or("").to_string(), args: args.to_vec(), ..Cmd::default() };
        // A wrapper or a shell in it is not taken apart here.
        !is_root(&program.text) && !is_shell(&run.name) && (under || !(FILE_CHANGERS.contains(&run.name.as_str()) || run.name == "sed" || run.name == "git")) && cmd_inside(&run, None, base, project)
    });
    // A search that neither deletes nor runs something that changes files may look anywhere.
    runs && (under || !c.args.iter().any(|w| w.text == "-delete"))
}

fn git_loses(c: &Cmd) -> bool {
    let lower = joined(&c.args).to_lowercase();
    ["reset --hard", "clean", "checkout --", "branch -d", "stash drop"].iter().any(|verb| lower.contains(verb))
}

/// The folders `git` is told to work in (`None`: the option has no value).
fn git_folders(c: &Cmd) -> impl Iterator<Item = Option<Word>> + '_ {
    c.args.iter().enumerate().filter_map(|(i, w)| match w.text.as_str() {
        "-C" | "--git-dir" | "--work-tree" => Some(c.args.get(i + 1).cloned()),
        t if t.starts_with("--git-dir=") || t.starts_with("--work-tree=") => Some(Some(Word { text: t.split_once('=').map(|(_, v)| v.to_string()).unwrap_or_default(), ..w.clone() })),
        _ => None,
    })
}

fn texts_of(c: &Cmd) -> Vec<String> {
    c.args.iter().map(|w| w.text.clone()).collect()
}

fn joined(args: &[Word]) -> String {
    args.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// Whether the words of a program that changes no file by itself hold a danger word where a command could stand: a remote or a
/// contained shell, a wrapper that is not taken apart, the code of an interpreter. The text of a local shell was read as commands.
fn hides_a_danger(c: &Cmd) -> bool {
    let shell = is_shell(&c.name) || c.name == "eval";
    if !shell && is_runner(&c.name, &texts_of(c)) {
        let all = format!("{}\n{}", joined(&c.args), c.inputs.join("\n"));
        return !mentioned(&all).is_empty() || crate::safety::loss::first_class(&all).is_some();
    }
    let texts: Vec<&str> = match c.role() {
        Role::Prose => return false,
        Role::Code => c.args.iter().map(|w| w.text.as_str()).chain(c.inputs.iter().map(String::as_str)).collect(),
        // A quoted text with several words was read as commands of its own.
        Role::Other => (0..c.args.len()).filter(|i| !c.prose(*i) && !(c.args[*i].quoted && c.args[*i].text.contains(char::is_whitespace))).map(|i| c.args[i].text.as_str()).collect(),
    };
    c.name != "eval" && !mentioned(&texts.join(" ")).is_empty()
}
