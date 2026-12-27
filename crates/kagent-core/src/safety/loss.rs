//! What a command line destroys, in plain words with the concrete object, for its card (tools.md section 16). `hits` decides (a danger
//! word counts where a program runs); `losses` says it. The text of a command is untrusted: names are shown with hidden characters
//! written out and are cut.

use std::path::{Path, PathBuf};

use super::programs::{programs, Program};
use super::shape::{line, Redir, Role, Word};
use crate::agent::hooks::protect::{command_folder, resolve, tilde};
use crate::tool::Risk;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Power,
    Delete,
    Disk,
    Kill,
    Git,
    Overwrite,
    Package,
}

impl Class {
    /// In a few words, without the object (what is said of a command out loud, voice.md section 12).
    pub fn words(self) -> &'static str {
        match self {
            Self::Power => "it powers off, reboots or ends the session",
            Self::Delete => "it deletes files",
            Self::Disk => "it writes to a disk or partition directly",
            Self::Kill => "it kills processes",
            Self::Git => "it throws away git work",
            Self::Overwrite => "it overwrites or truncates a file",
            Self::Package => "it removes packages",
        }
    }
}

const ORDER: [Class; 7] = [Class::Power, Class::Delete, Class::Disk, Class::Kill, Class::Git, Class::Overwrite, Class::Package];

/// Programs that run a command given in their words, which the parser does not take apart: a danger word anywhere in them counts.
pub(crate) const RUNNERS: &[&str] = &[
    "eval", "ssh", "docker", "podman", "distrobox", "toolbox", "adb", "parallel", "busybox", "toybox", "trap", "tmux", "screen", "at", "batch", "kubectl", "lxc", "machinectl", "nsenter", "entr",
    "start-stop-daemon", "hyperfine", "alias", "nix-shell", "expect", "make-chroot-jail", "fakeroot", "bwrap", "setpriv", "gdb",
];

/// How the code of an interpreter starts a program (`os.system`, `subprocess.run`, `execSync`, `spawn`, `popen`, backticks).
const STARTS: &[&str] = &["system", "subprocess", "popen", "exec", "spawn", "command.new", "qx", "`"];

/// What a program of the line destroys by itself.
pub(super) fn class_of(p: &Program) -> Option<Class> {
    let name = p.name.to_lowercase();
    let args: Vec<String> = p.args.iter().map(|a| a.to_lowercase()).collect();
    let any = |names: &[&str]| args.iter().any(|a| names.contains(&a.as_str()));
    let starts = |prefix: &str| args.iter().any(|a| a.starts_with(prefix));
    match name.as_str() {
        "reboot" | "poweroff" | "shutdown" | "halt" => Some(Class::Power),
        "systemctl" if any(&["reboot", "poweroff", "halt", "kexec"]) => Some(Class::Power),
        "loginctl" if starts("terminate") || starts("kill") => Some(Class::Power),
        "rm" | "rmdir" | "shred" | "unlink" => Some(Class::Delete),
        "find" if any(&["-delete"]) => Some(Class::Delete),
        "wipefs" | "dd" | "fdisk" | "parted" | "sgdisk" | "mkswap" => Some(Class::Disk),
        n if n.starts_with("mkfs") => Some(Class::Disk),
        "kill" | "pkill" | "killall" | "xkill" => Some(Class::Kill),
        "git" => {
            // The subcommand: a message or a branch name that is one of these words is not.
            let mut i = 0;
            while args.get(i).is_some_and(|a| a.starts_with('-')) {
                i += if matches!(p.args[i].as_str(), "-C" | "-c" | "--git-dir" | "--work-tree") { 2 } else { 1 };
            }
            let lost = match args.get(i).map(String::as_str) {
                Some("reset") => any(&["--hard"]),
                Some("clean") => true,
                Some("push") => forces_push(&args),
                Some("checkout") => any(&["--"]),
                Some("branch") => any(&["-d"]),
                _ => false,
            };
            lost.then_some(Class::Git)
        }
        "truncate" => Some(Class::Overwrite),
        "apt" | "apt-get" | "dnf" | "pacman" if any(&["remove", "purge", "autoremove", "-r", "-rns"]) => Some(Class::Package),
        _ => None,
    }
}

/// `git push` that rewrites the branch on the remote: `--force`, `-f` (also in a cluster), `+branch`.
pub(crate) fn forces_push(args: &[String]) -> bool {
    let after = args.iter().skip_while(|a| *a != "push").skip(1);
    after.into_iter().any(|a| a.starts_with("--force") || (a.starts_with('-') && !a.starts_with("--") && a.contains('f')) || (a.starts_with('+') && a.len() > 1))
}

/// The words of a text that are danger words wherever they stand: for a line that cannot be read surely, and for prose.
pub fn mentioned(text: &str) -> Vec<Class> {
    let c = text.to_lowercase();
    let words: Vec<&str> = c.split(|ch: char| ch.is_whitespace() || ";|&()`$\"'=".contains(ch)).filter(|w| !w.is_empty()).map(|w| w.rsplit('/').next().unwrap_or(w)).collect();
    let has = |w: &str| words.contains(&w);
    let mut out = Vec::new();
    let mut add = |hit: bool, class: Class| {
        if hit {
            out.push(class);
        }
    };
    add(["reboot", "poweroff", "shutdown", "halt"].iter().any(|w| has(w)) || c.contains("systemctl kexec") || c.contains("loginctl terminate") || c.contains("loginctl kill"), Class::Power);
    add(["rm", "rmdir", "shred", "unlink", "wipefs"].iter().any(|w| has(w)) || c.contains("find ") && c.contains(" -delete"), Class::Delete);
    add(words.iter().any(|w| w.starts_with("mkfs") || ["dd", "fdisk", "parted", "sgdisk", "mkswap"].contains(w)), Class::Disk);
    add(["kill", "pkill", "killall", "xkill"].iter().any(|w| has(w)), Class::Kill);
    add(["git reset --hard", "git clean", "git push --force", "git push -f", "git checkout -- ", "git branch -d"].iter().any(|g| c.contains(g)) || c.contains("git push") && c.contains(" +"), Class::Git);
    add(has("truncate"), Class::Overwrite);
    add(["apt", "apt-get", "dnf", "pacman"].iter().any(|w| has(w)) && ["remove", "purge", "autoremove", "-r", "-rns"].iter().any(|w| has(w)), Class::Package);
    out
}

/// What the line destroys, by class, with the program that does it (`None`: seen in a text that cannot be taken apart).
fn hits(cmd: &str) -> Vec<(Class, Option<Program>)> {
    let progs = programs(cmd);
    let mut out: Vec<(Class, Option<Program>)> = progs.iter().filter_map(|p| class_of(p).map(|c| (c, Some(p.clone())))).collect();
    // Fail closed: what cannot be read surely, or is built when it runs, is judged by its words, as text.
    if super::scan::scan(cmd).odd || progs.iter().any(|p| p.name.is_empty() || p.unread_input) {
        out.extend(mentioned(cmd).into_iter().map(|c| (c, None)));
    }
    let read = line(cmd);
    out.extend(super::handed::handed(cmd, &read, &progs).into_iter().map(|c| (c, None)));
    // The code of an interpreter that starts a program holds a command as a text.
    for c in read.cmds.iter().filter(|c| c.role() == Role::Code) {
        let code = c.args.iter().map(|a| a.text.as_str()).chain(c.inputs.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
        let lower = code.to_lowercase();
        if STARTS.iter().any(|s| lower.contains(s)) {
            out.extend(mentioned(&code).into_iter().map(|c| (c, None)));
        }
    }
    if super::scan::destructive_redirect(cmd) {
        out.push((Class::Overwrite, None));
    }
    out
}

/// The classes of what the line destroys.
pub(super) fn classes(cmd: &str) -> Vec<Class> {
    hits(cmd).into_iter().map(|(c, _)| c).collect()
}

/// The first class of the line, in the order a card names them.
pub fn first_class(cmd: &str) -> Option<Class> {
    let found = hits(cmd);
    ORDER.into_iter().find(|c| found.iter().any(|(h, _)| h == c))
}

/// One thing a line destroys: the sentence of its card and its risk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loss {
    pub said: String,
    pub risk: Risk,
}

/// Everything the line destroys when it runs in `cwd` (`None`: the conversation's folder).
pub fn losses(cmd: &str, cwd: Option<&str>) -> Vec<Loss> {
    let found = hits(cmd);
    if found.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Loss> = Vec::new();
    let mut add = |l: Loss| {
        if !out.iter().any(|o| o.said == l.said) {
            out.push(l);
        }
    };
    // The programs in their order, a `cd` followed.
    let mut at = command_folder(cwd);
    for p in programs(cmd) {
        if matches!(p.name.as_str(), "cd" | "pushd") {
            at = resolve(p.args.iter().find(|a| !a.starts_with('-')).map(String::as_str).unwrap_or("~"), &at);
        }
        if let Some(class) = class_of(&p) {
            add(said(class, &p, &at));
        }
    }
    for (class, p) in &found {
        if p.is_none() && !(*class == Class::Overwrite && super::scan::destructive_redirect(cmd)) && !found.iter().any(|(c, q)| c == class && q.is_some()) {
            add(Loss { said: format!("{}, in a command inside the command", third_person(*class)), risk: risk_of(*class) });
        }
    }
    if super::scan::destructive_redirect(cmd) {
        let written = redirects(cmd, cwd);
        if written.is_empty() {
            add(Loss { said: "writes a file in a way that cannot be read surely before it runs".into(), risk: Risk::Medium });
        }
        written.into_iter().for_each(add);
    }
    out
}

/// The sentence of a card for `found` (at most 4 things) and the highest risk of them.
pub fn sentence(found: &[Loss]) -> Option<(String, Risk)> {
    let risk = found.iter().map(|l| l.risk).max()?;
    let mut said: Vec<String> = found.iter().take(4).map(|l| l.said.clone()).collect();
    if found.len() > 4 {
        said.push(format!("and {} more", found.len() - 4));
    }
    Some((said.join("; "), risk))
}

fn risk_of(class: Class) -> Risk {
    match class {
        Class::Disk => Risk::Critical,
        Class::Kill | Class::Overwrite => Risk::Medium,
        _ => Risk::High,
    }
}

fn third_person(class: Class) -> &'static str {
    class.words().strip_prefix("it ").unwrap_or(class.words())
}

/// A name of the command for a card: hidden characters written out, at most 100 characters.
fn name(text: &str) -> String {
    let t = super::shown(text, false);
    if t.chars().count() > 100 { format!("{}...", t.chars().take(100).collect::<String>()) } else { t }
}

fn built(arg: &str) -> bool {
    arg.contains('$') || arg.contains('`') || arg.contains("<(")
}

fn path_name(arg: &str, at: &Path) -> String {
    name(&tilde(&resolve(arg, at)))
}

/// At most three names, then how many more.
fn list(names: Vec<String>) -> String {
    let more = names.len().saturating_sub(3);
    let shown = names.into_iter().take(3).collect::<Vec<_>>().join(", ");
    if more > 0 { format!("{shown} and {more} more") } else { shown }
}

fn said(class: Class, p: &Program, at: &Path) -> Loss {
    let operands: Vec<&String> = p.args.iter().filter(|a| !a.starts_with('-')).collect();
    let said = match class {
        Class::Delete => deletes(p, &operands, at),
        Class::Kill => ends(p, &operands),
        Class::Power => match p.name.as_str() {
            "loginctl" => "ends a login session: unsaved work in it is lost".into(),
            _ if p.name == "reboot" || p.args.iter().any(|a| matches!(a.as_str(), "reboot" | "kexec" | "-r")) => "restarts the computer: unsaved work in every program is lost".into(),
            _ => "switches the computer off: unsaved work in every program is lost".into(),
        },
        Class::Disk => {
            let to: Vec<String> = match p.name.as_str() {
                "dd" => p.args.iter().filter_map(|a| a.strip_prefix("of=")).map(name).collect(),
                _ => operands.iter().filter(|a| a.starts_with('/')).map(|a| name(a)).collect(),
            };
            match (p.name.as_str(), to.is_empty()) {
                ("dd", true) => "copies raw data with dd".into(),
                ("dd", false) if !to[0].starts_with("/dev/") => return Loss { said: format!("writes raw data over {}", list(to)), risk: Risk::High },
                (_, true) => format!("changes a disk or partition directly with {}", name(&p.name)),
                (n, false) if n.starts_with("mkfs") || n == "mkswap" || n == "wipefs" => format!("erases what is on {}", list(to)),
                (_, false) => format!("writes directly to {}", list(to)),
            }
        }
        Class::Git => git(p, at),
        Class::Overwrite => {
            let files: Vec<String> = operands.iter().filter(|a| !built(a)).map(|a| path_name(a, at)).collect();
            if files.is_empty() { "cuts off files whose names are built when it runs".into() } else { format!("cuts off the content of {}", list(files)) }
        }
        Class::Package => {
            let packages: Vec<String> = operands.iter().filter(|a| !matches!(a.to_lowercase().as_str(), "remove" | "purge" | "autoremove")).map(|a| name(a)).collect();
            match packages.len() {
                0 => "removes packages that nothing needs any more".into(),
                1 => format!("removes the package {}", packages[0]),
                _ => format!("removes the packages {}", list(packages)),
            }
        }
    };
    Loss { said, risk: risk_of(class) }
}

fn deletes(p: &Program, operands: &[&String], at: &Path) -> String {
    if p.name == "find" {
        let roots: Vec<String> = p.args.iter().take_while(|a| !a.starts_with('-')).filter(|a| !built(a)).map(|a| path_name(a, at)).collect();
        return format!("deletes the files that match under {}", if roots.is_empty() { path_name(".", at) } else { list(roots) });
    }
    if operands.is_empty() {
        return "deletes the files that another command lists".into();
    }
    let known: Vec<&&String> = operands.iter().filter(|a| !built(a) && a.as_str() != "{}").collect();
    if known.is_empty() {
        return "deletes files whose names are built when it runs".into();
    }
    let recursive = p.args.iter().any(|a| a == "--recursive" || (a.starts_with('-') && !a.starts_with("--") && a.contains(['r', 'R'])));
    let globbed = known.iter().any(|a| a.contains(['*', '?']));
    let one_file = known.len() == 1 && !globbed && !recursive && !resolve(known[0], at).is_dir();
    let names = list(known.iter().map(|a| path_name(a, at)).collect());
    let rest = if known.len() < operands.len() { ", and files whose names are built when it runs" } else { "" };
    let what = match (one_file, globbed, recursive) {
        (true, _, _) => "deletes the file",
        (_, true, _) => "deletes files matching",
        (_, _, true) => "deletes files under",
        _ => "deletes",
    };
    format!("{what} {names}{rest}")
}

/// What ending process `pid` ends: its name, and whether KAgent started it.
pub fn ends_process(pid: i64) -> String {
    let program = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|n| name(n.trim())).filter(|n| !n.is_empty());
    match program {
        None => format!("ends process {pid} (no such process now)"),
        Some(n) if u32::try_from(pid).is_ok_and(crate::tools::exec::started_here) => format!("ends process {pid} ({n}), started by KAgent"),
        Some(n) => format!("ends process {pid} ({n}), not started by KAgent: unsaved work in it can be lost"),
    }
}

fn ends(p: &Program, operands: &[&String]) -> String {
    if p.name != "kill" {
        let names: Vec<String> = operands.iter().filter(|a| !built(a)).map(|a| name(a)).collect();
        return if names.is_empty() { "ends processes chosen when it runs".into() } else { format!("ends every process named {}: unsaved work in it can be lost", list(names)) };
    }
    let pids: Vec<String> = operands.iter().filter_map(|a| a.parse::<i64>().ok()).map(ends_process).collect();
    if pids.is_empty() { "ends processes chosen when it runs".into() } else { list(pids) }
}

fn git(p: &Program, at: &Path) -> String {
    let after = |opt: &str| p.args.iter().position(|a| a == opt).and_then(|i| p.args.get(i + 1));
    let folder = path_name(after("-C").map(String::as_str).unwrap_or("."), at);
    let has = |w: &str| p.args.iter().any(|a| a == w);
    if has("push") {
        return format!("overwrites the branch on the remote with git push --force, from {folder}");
    }
    if has("branch") {
        let names: Vec<String> = p.args.iter().skip_while(|a| *a != "branch").skip(1).filter(|a| !a.starts_with('-')).map(|a| name(a)).collect();
        return format!("deletes the git branch {} in {folder}", list(names));
    }
    if has("clean") {
        return format!("deletes files git does not track in {folder}");
    }
    format!("throws away uncommitted git work in {folder}")
}

/// A redirect to a standard device or to a file descriptor.
pub(crate) fn writes_nothing(kind: Redir, w: &Word) -> bool {
    let t = w.text.as_str();
    ["/dev/null", "/dev/stdout", "/dev/stderr", "/dev/tty"].contains(&t) || t.starts_with("/dev/fd/") || (kind == Redir::DupOrOutput && !w.expand && t.chars().all(|ch| ch.is_ascii_digit() || ch == '-'))
}

/// The files the redirects of the line write.
fn redirects(cmd: &str, cwd: Option<&str>) -> Vec<Loss> {
    let mut at: PathBuf = command_folder(cwd);
    let mut out = Vec::new();
    for c in line(cmd).cmds {
        if c.name == "cd" || c.name == "pushd" {
            at = resolve(c.args.iter().map(|a| a.text.as_str()).find(|a| !a.starts_with('-')).unwrap_or("~"), &at);
        }
        for (kind, w) in &c.writes {
            let t = w.text.as_str();
            if writes_nothing(*kind, w) {
                continue;
            }
            if w.expand {
                out.push(Loss { said: "writes a file whose name is built when it runs".into(), risk: Risk::Medium });
                continue;
            }
            let path = resolve(t, &at);
            let shown = path_name(t, &at);
            let meta = std::fs::metadata(&path).ok();
            out.push(match (kind, meta) {
                (_, None) => Loss { said: format!("creates the file {shown}"), risk: Risk::Low },
                (_, Some(m)) if !m.is_file() => Loss { said: format!("writes directly to {shown}"), risk: if t.starts_with("/dev/") { Risk::Critical } else { Risk::Medium } },
                (Redir::Append, Some(m)) => Loss { said: format!("adds to the end of {shown} (existing file, {} bytes)", m.len()), risk: Risk::Low },
                (_, Some(m)) => Loss { said: format!("overwrites {shown} (existing file, {} bytes)", m.len()), risk: Risk::Medium },
            });
        }
    }
    out
}

#[cfg(test)]
#[path = "loss_tests.rs"]
mod tests;
