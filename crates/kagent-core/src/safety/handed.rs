//! A command that a line hands to another program (tools.md section 16, security work): to a remote or contained shell, to a program this
//! does not know, to `awk` or to `git -c`. The program parser does not take these apart, so their words are read; what cannot be placed
//! asks, it never runs because nothing was recognised.

use super::loss::{class_of, classes, mentioned, Class, RUNNERS};
use super::programs::{programs, Program};
use super::root::base;
use super::scan::SHELLS;
use super::shape::{Cmd, Line, Role, MESSAGES};

/// Programs whose arguments are files, names, numbers or subcommands of their own, never a command they start: a danger word among them is
/// one of those (`man rm`, `cargo test truncate`, `apt install parted`). A program that is not here, and is given one, asks.
const KNOWN: &[&str] = &[
    // The shell's own words.
    "for", "case", "select", "set", "local", "declare", "export", "unset", "return", "exit", "test", "[", "[[", "cd", "pushd", "type", "read", "hash", "true", "false", "printf", ":",
    // Files and texts.
    "ls", "cat", "tac", "head", "tail", "less", "more", "stat", "file", "wc", "sort", "uniq", "cut", "tr", "diff", "cmp", "sed", "awk", "gawk", "mawk", "tee", "touch", "mkdir", "cp", "mv", "ln", "install", "chmod", "chown",
    "find", "locate", "tree", "du", "df", "tar", "zip", "unzip", "gzip", "rsync", "scp", "curl", "wget", "basename", "dirname", "realpath", "readlink", "md5sum", "sha256sum", "xxd", "od", "strings", "vim", "nano", "kate", "code",
    "xclip", "wl-copy", "psql", "mysql", "sqlite3", "bc", "patch", "mail", "column", "fold", "nl", "paste", "join", "comm", "exa", "eza", "bat",
    // What tells about programs.
    "man", "which", "whereis", "whatis", "apropos", "info", "tldr", "help", "ps", "pgrep", "pidof", "lsof", "journalctl",
    // Packages and builds: their words are packages, targets and tests.
    "apt", "apt-get", "apt-cache", "dpkg", "dnf", "rpm", "pacman", "yay", "snap", "brew", "pip", "pip3", "pipx", "uv", "npm", "npx", "pnpm", "yarn", "cargo", "rustc", "go", "pytest", "ctest", "mvn", "gradle",
];

pub(super) fn known(name: &str) -> bool {
    KNOWN.contains(&name) || MESSAGES.contains(&name) || Cmd { name: name.into(), ..Cmd::default() }.role() != Role::Other
}

/// An argument that is a danger word by itself: `rm`, `/bin/rm`.
fn bare(text: &str) -> Vec<Class> {
    if text.contains(|c: char| c.is_whitespace() || "=;|&()".contains(c)) || (text.contains('/') && !text.starts_with('/')) { Vec::new() } else { mentioned(base(text)) }
}

/// Whether the program runs a command given in its words somewhere this reading does not follow: it is one of `RUNNERS`, or an unknown
/// one that is given such a program or a shell (`sshpass -p x ssh host ...`).
pub(crate) fn is_runner(name: &str, args: &[String]) -> bool {
    RUNNERS.contains(&name) || (!known(name) && !SHELLS.contains(&name) && args.iter().any(|a| RUNNERS.contains(&base(a)) || SHELLS.contains(&base(a))))
}

/// What a text loses when it is run as a command line. It may be a sentence as well (`--name 'the old kill switch'`), so a danger word
/// counts only where a program runs, or in the words of a runner.
fn as_command(text: &str) -> Vec<Class> {
    let progs = programs(text);
    if progs.iter().any(|p| is_runner(&p.name, &p.args)) { mentioned(text) } else { progs.iter().filter_map(class_of).collect() }
}

/// `git -c alias.x='!command'`, `git -c core.pager=...`: a command in the value of a setting.
pub(crate) fn git_setting(c: &Cmd) -> Vec<Class> {
    c.args.windows(2).filter(|w| w[0].text == "-c").filter_map(|w| w[1].text.split_once('=')).flat_map(|(_, value)| classes(value.trim_start_matches('!'))).collect()
}

/// What the commands that the programs of `l` hand on destroy, by their words.
pub(super) fn handed(cmd: &str, l: &Line, progs: &[Program]) -> Vec<Class> {
    let mut out = Vec::new();
    if progs.iter().any(|p| p.piped && is_runner(&p.name, &p.args)) {
        // The other shell runs what the line prints.
        out.extend(mentioned(cmd));
    }
    // The programs of the texts that surely run; a quoted text of an unknown program may be a sentence (`as_command`).
    for p in progs.iter().filter(|p| !p.name.is_empty()) {
        if is_runner(&p.name, &p.args) {
            out.extend(mentioned(&p.args.join(" ")));
        } else if !known(&p.name) {
            out.extend(p.args.iter().flat_map(|a| bare(a)));
        }
    }
    for c in &l.cmds {
        let name = c.name.as_str();
        let args: Vec<String> = c.args.iter().map(|a| a.text.clone()).collect();
        if is_runner(name, &args) {
            out.extend(c.inputs.iter().flat_map(|t| mentioned(t)));
        } else if name == "git" {
            out.extend(git_setting(c));
        } else if matches!(name, "awk" | "gawk" | "mawk") {
            let code = args.join(" ");
            if code.contains("system") || code.contains("| \"") || code.contains("|\"") {
                out.extend(mentioned(&code));
            }
        } else if !name.is_empty() && !known(name) {
            // `xterm -e 'rm x'`: a text of several words may be a command line.
            out.extend(c.args.iter().filter(|a| a.quoted && a.text.contains(char::is_whitespace)).flat_map(|a| as_command(&a.text)));
            if !SHELLS.contains(&name) {
                out.extend(c.inputs.iter().flat_map(|t| as_command(t)));
            }
        }
    }
    out
}
