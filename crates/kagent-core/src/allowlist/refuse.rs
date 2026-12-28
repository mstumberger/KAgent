//! What is never allow-listable (allow-list.md section 4): the programs of classes A to D2, I and L by name, the options of
//! class E, and the sensitive places of class G. Checked when an entry is added, loaded and matched.

use std::path::{Path, PathBuf};

/// Class A: root or another user.
const ROOT: &[&str] = &[
    "sudo", "sudoedit", "doas", "pkexec", "su", "run0", "runuser", "setpriv", "chroot", "nsenter", "unshare", "capsh",
    "systemd-run", "machinectl", "kagent-priv",
];
/// Class B: shells.
const SHELLS: &[&str] = &[
    "sh", "bash", "dash", "zsh", "ksh", "mksh", "fish", "csh", "tcsh", "yash", "rbash", "busybox", "toybox", "nu", "elvish",
    "xonsh", "pwsh",
];
/// Class C, whole names.
const INTERPRETERS: &[&str] = &[
    "irb", "luajit", "deno", "bun", "wish", "expect", "R", "Rscript", "julia", "java", "jshell", "groovy", "scala", "guile",
    "racket", "sbcl", "awk", "gawk", "mawk", "nawk", "gdb", "lldb", "sqlite3", "psql", "mysql", "mariadb", "vi", "vim",
    "nvim", "ex", "ed", "emacs",
];
/// Class C, any ending (`python3.12`, `perl5.36`, `nodejs`).
const INTERPRETER_FAMILIES: &[&str] = &["python", "pypy", "ipython", "perl", "ruby", "php", "lua", "node", "tclsh"];
/// Class D: programs that start another program.
const STARTERS: &[&str] = &[
    "env", "xargs", "nice", "nohup", "time", "timeout", "stdbuf", "ionice", "chrt", "taskset", "setsid", "watch", "flock",
    "parallel", "strace", "ltrace", "valgrind", "script", "ssh", "dbus-send", "gdbus", "busctl", "qdbus", "xdg-open", "gio",
    "kioclient", "kioclient5", "kde-open", "gtk-launch", "exec", "eval", "command", "builtin",
];
/// Class D2: build tools and package runners (the code is in the working folder).
const BUILDERS: &[&str] = &[
    "make", "gmake", "cmake", "ninja", "meson", "cargo", "go", "npm", "npx", "pnpm", "yarn", "pipx", "uv", "uvx", "poetry",
    "pdm", "hatch", "tox", "nox", "pytest", "gradle", "gradlew", "mvn", "ant", "sbt", "rake", "bundle", "gem", "composer",
    "just",
];
/// Class D2, any ending (`pip3`, `pip3.12`).
const BUILDER_FAMILIES: &[&str] = &["pip"];

/// Class I: capture and firewall programs (network-guard.md S-28): they read other people's traffic or cut the network, and `dumpcap`
/// may capture without root through its file capabilities. The multi-call programs are what `iptables`, `ip6tables`, `ebtables` and
/// their links end at, so a link of another name to them is refused by the file it ends at.
const CAPTURE: &[&str] = &[
    "tcpdump", "tshark", "dumpcap", "tcpflow", "ngrep", "nft", "ebtables", "arptables", "ufw", "firewall-cmd", "firewall-offline-cmd",
    "xtables-nft-multi", "xtables-legacy-multi", "xtables-multi",
];
/// Class I, any ending (`iptables-save`, `ip6tables-nft`).
const CAPTURE_FAMILIES: &[&str] = &["iptables", "ip6tables"];

/// Class F by name: programs the destructive detector names (`safety::destructive_reason`), so that the same file under
/// another name (`/usr/bin/gnurm`) is refused too.
const DESTRUCTIVE: &[&str] = &[
    "rm", "rmdir", "shred", "unlink", "wipefs", "dd", "fdisk", "sfdisk", "cfdisk", "parted", "sgdisk", "gdisk", "mkswap", "mkfs",
    "mkfs.ext4", "mkfs.ext3", "mkfs.vfat", "mkfs.fat", "mkfs.btrfs", "mkfs.xfs", "kill", "pkill", "killall", "xkill", "reboot",
    "poweroff", "shutdown", "halt", "truncate",
];

/// Class E: options that make a program run another one or write elsewhere.
const CODE_OPTIONS: &[(&str, &[&str])] = &[
    ("git", &["-c", "--config-env", "--exec-path", "--upload-pack", "--receive-pack", "--ext-diff"]),
    ("find", &["-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0", "-fprintf", "-fls"]),
    ("sed", &["-i", "--in-place", "-f", "--file"]),
    ("tar", &["--to-command", "--use-compress-program", "-I", "--checkpoint-action", "--info-script", "--new-volume-script", "-F"]),
    ("rsync", &["-e", "--rsh", "--rsync-path"]),
];

/// Why a program of this base name is never allow-listable, with its class; `None`: it may be.
pub fn program_refusal(base: &str) -> Option<String> {
    let family = |list: &[&str]| list.iter().any(|f| base.starts_with(f));
    let why = if DESTRUCTIVE.contains(&base) || base.starts_with("mkfs") {
        "is destructive: it asks every time (class F)"
    } else if ROOT.contains(&base) {
        "runs a program as root or as another user (class A)"
    } else if SHELLS.contains(&base) {
        "is a shell: it runs any text as code (class B)"
    } else if INTERPRETERS.contains(&base) || family(INTERPRETER_FAMILIES) {
        "is an interpreter: it runs code from an argument, a file or its own commands, which no pattern can limit (class C)"
    } else if STARTERS.contains(&base) {
        "starts another program, which would not be the entry's (class D)"
    } else if BUILDERS.contains(&base) || family(BUILDER_FAMILIES) {
        "runs the code of the working folder, which the agent can write (class D2)"
    } else if CAPTURE.contains(&base) || family(CAPTURE_FAMILIES) {
        "captures traffic or changes the firewall (class I)"
    } else if crate::safety::cluster::is_program(base) {
        "reaches a cluster: one line can change it or print its Secrets; the kube tool reads without asking (class L)"
    } else {
        return None;
    };
    Some(format!("{base} {why}"))
}

/// Why the resolved program file is refused because it IS one of the refused or destructive programs under another name
/// (`/usr/bin/gnurm` is `rm`): its own name is refused, or its path is the resolved path of such a name in the fixed path.
pub fn file_refusal(real: &Path) -> Option<String> {
    // A link is judged by the file it ends at as well as by the name typed: `fw -> xtables-nft-multi` is that program.
    if let Some(why) = real.file_name().and_then(|n| program_refusal(n.to_str()?)) {
        return Some(format!("{}: {why}", real.display()));
    }
    let lists: [(&[&str], &str); 8] = [
        (ROOT, "class A"),
        (SHELLS, "class B"),
        (INTERPRETERS, "class C"),
        (STARTERS, "class D"),
        (BUILDERS, "class D2"),
        (DESTRUCTIVE, "class F: destructive asks every time"),
        (CAPTURE, "class I: capture and firewall programs"),
        (crate::safety::cluster::PROGRAMS, "class L: cluster programs"),
    ];
    for (names, class) in lists {
        for name in names {
            let same = super::program::FIXED_PATH.iter().any(|d| std::fs::canonicalize(Path::new(d).join(name)).is_ok_and(|p| p == real));
            if same {
                return Some(format!("{} is {name} ({class})", real.display()));
            }
        }
    }
    None
}

/// Why this argument of `base` is refused as an option that runs code or writes elsewhere (class E): also `--x=y`, and
/// a one-letter option anywhere in a cluster of short options or glued to its value (`-ni`, `-avze`, `-i.bak`).
pub fn option_refusal(base: &str, arg: &str) -> Option<String> {
    let (_, options) = CODE_OPTIONS.iter().find(|(p, _)| *p == base)?;
    let short = arg.starts_with('-') && !arg.starts_with("--");
    let hit = options.iter().any(|o| {
        arg == *o
            || arg.strip_prefix(o).is_some_and(|rest| rest.starts_with('='))
            || (o.len() == 2 && short && o[1..].chars().all(|letter| arg[1..].contains(letter)))
    });
    hit.then(|| format!("{base} {arg}: this option runs another program or writes elsewhere (class E)"))
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
}

/// The sensitive places of class G, as written and resolved.
fn places() -> Vec<PathBuf> {
    let (config, data) = crate::agent::hooks::protect::dirs();
    let h = home();
    let mut out = vec![config, data, PathBuf::from("/etc/kagent"), PathBuf::from("/root")];
    for p in ["/etc/shadow", "/etc/gshadow", "/etc/sudoers", "/etc/sudoers.d"] {
        out.push(PathBuf::from(p));
    }
    for p in [".ssh", ".gnupg", ".password-store", ".local/share/keyrings", ".aws", ".kube", ".docker", ".codex", ".netrc", ".git-credentials"] {
        out.push(h.join(p));
    }
    let resolved: Vec<PathBuf> = out.iter().filter_map(|p| std::fs::canonicalize(p).ok()).collect();
    out.extend(resolved);
    out
}

/// A path inside a sensitive place (class G): KAgent's own config and data, credentials, root's files.
pub fn sensitive(path: &Path) -> bool {
    places().iter().any(|p| path.starts_with(p))
}

/// A folder that is or holds a sensitive place (`/home/o` holds `~/.ssh`), decided by the same list as `sensitive`: every protected place
/// is a fixed path, so what lies below a folder needs no walk (a link below it is the caller's to refuse).
pub fn holds_sensitive(path: &Path) -> bool {
    places().iter().any(|p| p.starts_with(path))
}

/// A folder that holds a sensitive place (`under: /home/o` holds `~/.ssh`): allowed, the match refuses inside.
pub(super) fn is_root_folder(path: &Path) -> bool {
    path == Path::new("/")
}
