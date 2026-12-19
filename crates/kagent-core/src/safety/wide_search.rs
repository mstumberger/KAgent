//! A search of the whole disk (tools.md section 5, #309): `find /`, `du /`, a recursive `grep` of `/` rarely ends within the shell's
//! time limit; the VST session ran three of them, each timed out. Read on the parsed programs (pipes, chains, `bash -c` bodies,
//! wrappers, substitutions); such a call asks in every mode (a card, not a refusal: the owner may want it, in the background it can
//! finish) and is never allow-listable (allow-list.md class K). The working folder counts (`cd / && find .`, a call with `cwd: "/"`),
//! and paths are normalised lexically (`/home/../`, `///`), never through the disk.

use super::programs::{programs, Program};

/// The reason on its card.
pub const REASON: &str = "searches the whole disk from /: it rarely finishes within the time limit; a search of the project or a named folder (/usr, /opt, ~) does";

/// Programs that walk every folder under a path they are given.
const WALKERS: [&str; 7] = ["find", "fd", "fdfind", "du", "tree", "rg", "ag"];

fn recursive(args: &[String], letters: &str) -> bool {
    args.iter().enumerate().any(|(i, a)| {
        a == "--recursive"
            || a == "--dereference-recursive"
            || a == "--directories=recurse"
            || a == "-drecurse"
            || (a == "-d" && args.get(i + 1).is_some_and(|v| v == "recurse"))
            || (a.starts_with('-') && !a.starts_with("--") && a[1..].chars().any(|c| letters.contains(c)))
    })
}

/// `path` resolved lexically against `cwd` (`None`: unknown) and `home`: `None` when it cannot be placed. `~` and `$HOME` are the
/// home folder; `.` and `..` are taken out (`..` of `/` is `/`); repeated slashes are one; a top-level `*` is the root itself.
pub fn normalise(path: &str, cwd: Option<&str>, home: Option<&str>) -> Option<String> {
    let path = path.trim_matches(|c| c == '"' || c == '\'');
    let rest = ["~", "$HOME", "${HOME}"].iter().find_map(|h| path.strip_prefix(h).filter(|r| r.is_empty() || r.starts_with('/')));
    let full = match rest {
        Some(r) => format!("{}{r}", home?),
        None if path.starts_with('/') => path.to_string(),
        None => format!("{}/{path}", cwd?),
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in full.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    // `/*` walks every top-level folder: the whole disk.
    if parts.len() == 1 && parts[0] == "*" {
        parts.clear();
    }
    Some(format!("/{}", parts.join("/")))
}

fn is_root(path: &str, cwd: Option<&str>, home: Option<&str>) -> bool {
    normalise(path, cwd, home).as_deref() == Some("/")
}

/// The paths a walker is given: its plain words that look like a path, or the working folder when it names none.
fn paths(p: &Program) -> Vec<String> {
    let named: Vec<String> = p
        .args
        .iter()
        .filter(|a| !a.starts_with('-') && (a.starts_with('/') || a.starts_with('~') || a.starts_with('.') || a.starts_with("$HOME") || a.starts_with("${HOME}")))
        .cloned()
        .collect();
    if named.is_empty() {
        vec![".".to_string()]
    } else {
        named
    }
}

/// Does this program of the line search the whole disk, with the working folder `cwd`?
fn searches_root(p: &Program, cwd: Option<&str>, home: Option<&str>) -> bool {
    let walks = match p.name.as_str() {
        // A shallow listing is not a search of the disk (security review 2 of #309, decided).
        "find" => !shallow(&p.args, "-maxdepth"),
        "tree" => !shallow(&p.args, "-L"),
        n if WALKERS.contains(&n) => true,
        "grep" | "egrep" | "fgrep" => recursive(&p.args, "rR"),
        "ls" => recursive(&p.args, "R"),
        _ => false,
    };
    let paths = if matches!(p.name.as_str(), "grep" | "egrep" | "fgrep" | "rg" | "ag") { super::search_args::paths(&p.name, &p.args) } else { paths(p) };
    walks && paths.iter().any(|path| is_root(path, cwd, home))
}

/// `option N` with N at most 2 (`find / -maxdepth 1`, `tree -L 2 /`).
fn shallow(args: &[String], option: &str) -> bool {
    args.iter().position(|a| a == option).and_then(|i| args.get(i + 1)).and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n <= 2)
}

/// Does the line search the whole disk, run in `cwd` (the call's `cwd`, `None` when it names none)? A `cd` or `pushd` in the line
/// moves the working folder for the programs after it.
pub fn whole_disk_in(cmd: &str, cwd: Option<&str>) -> bool {
    let home = std::env::var("HOME").ok();
    let home = home.as_deref();
    let mut cwd: Option<String> = cwd.and_then(|c| normalise(c, None, home));
    for p in programs(cmd) {
        if p.name == "cd" || p.name == "pushd" {
            let to = p.args.iter().find(|a| !a.starts_with('-')).map(String::as_str).unwrap_or("~");
            cwd = normalise(to, cwd.as_deref(), home);
            continue;
        }
        if searches_root(&p, cwd.as_deref(), home) {
            return true;
        }
    }
    false
}

/// Does the line search the whole disk (working folder unknown)?
pub fn whole_disk(cmd: &str) -> bool {
    whole_disk_in(cmd, None)
}

/// The reason, when the line searches the whole disk.
pub fn reason(cmd: &str) -> Option<String> {
    whole_disk(cmd).then(|| REASON.to_string())
}

/// The reason, when the line searches the whole disk from `cwd`.
pub fn reason_in(cmd: &str, cwd: Option<&str>) -> Option<String> {
    whole_disk_in(cmd, cwd).then(|| REASON.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_rooted_at_slash_are_whole_disk() {
        for cmd in [
            "find / -name \"carla*\" -type f 2>/dev/null | head -10",
            "find / -name \"vsthost\" -o -name \"vst~\" 2>/dev/null | head -10; find / -name \"dssi\" -type f",
            "which carla || find / -name carla -type f 2>/dev/null | head -5",
            "find // -name x",
            "find /. -name x",
            "du -sh /* 2>/dev/null | sort -h",
            "grep -rn secret /",
            "grep -R x / --include=*.conf",
            "rg carla /",
            "ls -laR /",
            "sudo find / -perm -4000",
            "bash -c 'find / -name x'",
            // Security review 1 of #309: the working folder, lexical paths, `grep -d recurse`, wrappers and substitutions.
            "cd / && find . -name x",
            "cd /usr && cd .. && find -name x",
            "find /home/../ -name x",
            "find /usr/.. -name x",
            "find /// -name x",
            "find /./. -name x",
            "grep -d recurse x /",
            "grep --directories=recurse x /",
            "ls \"$(find / -name x)\"",
            "systemd-run --user find / -name x",
            "pushd / && du -sh .",
        ] {
            assert!(whole_disk(cmd), "{cmd}");
            assert_eq!(reason(cmd).as_deref(), Some(REASON));
        }
    }

    #[test]
    fn the_calls_working_folder_counts() {
        assert!(whole_disk_in("find . -name x", Some("/")));
        assert!(whole_disk_in("find -name x", Some("/")));
        assert!(whole_disk_in("grep -r x", Some("/")));
        assert!(whole_disk_in("du -sh", Some("//")));
        assert!(whole_disk_in("find .. -name x", Some("/usr")));
        assert!(!whole_disk_in("find . -name x", Some("/usr")));
        assert!(!whole_disk_in("cd /usr && find . -name x", Some("/")));
        assert_eq!(reason_in("rg x", Some("/")).as_deref(), Some(REASON));
    }

    #[test]
    fn paths_are_normalised_lexically() {
        let home = Some("/home/o");
        assert_eq!(normalise("/home/../", None, home).as_deref(), Some("/"));
        assert_eq!(normalise("~/../..", None, home).as_deref(), Some("/"));
        assert_eq!(normalise("$HOME/..", None, home).as_deref(), Some("/home"));
        assert_eq!(normalise("a/../..", Some("/x"), home).as_deref(), Some("/"));
        assert_eq!(normalise("/*", None, home).as_deref(), Some("/"));
        assert_eq!(normalise("/*/", None, home).as_deref(), Some("/"));
        assert_eq!(normalise("/usr/*", None, home).as_deref(), Some("/usr/*"));
        assert_eq!(normalise(".", None, home), None, "a relative path with no working folder is not placed");
    }

    #[test]
    fn narrower_searches_are_not() {
        for cmd in [
            "find /usr -name \"vst*\" -type f 2>/dev/null | head -20",
            "find /home/o/VST/Schranz/build -name \"*.vst3\"",
            "find . -name x",
            "find ~ -name x",
            "du -sh /var/* 2>/dev/null | sort -rh | head",
            "grep x /",
            "grep -c x /etc/hosts",
            "ls -la /",
            "echo find / -name x",
            "cat /",
            "grep -d skip x /",
        ] {
            assert!(!whole_disk(cmd), "{cmd}");
        }
    }
}
