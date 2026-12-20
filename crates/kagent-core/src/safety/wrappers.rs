//! Programs that run another program given in their arguments (security review 1 of #309): `systemd-run P`, `flock f P`,
//! `script -c "P"`, `env -S "P"`, `find ... -exec P \;`, `coproc P`, and a few more. `safety::programs` reads the program inside as a
//! program of the line too, so an install or a search of the whole disk behind a wrapper is seen. These are not prefixes of
//! `root::PREFIXES`: the scan keeps judging the wrapper itself (`systemd-run ls` starts a unit, `script` writes a file), so nothing
//! becomes read-only by this list. Fail closed: a wrapper's options are skipped generously.

use super::lex::Word;
use super::root::base;

/// What a wrapper runs.
pub(super) enum Inner<'a> {
    /// Words that form a simple command (`systemd-run --user flatpak install x`).
    Words(&'a [Word]),
    /// A command line in one word (`script -qc "flatpak install x"`).
    Body(String),
}

/// Wrappers whose command follows their options, with the options that take a value and the count of plain words before the command.
const WRAPPERS: &[(&str, &[&str], usize)] = &[
    (
        "systemd-run",
        &[
            "-p", "--property", "-u", "--unit", "--slice", "-E", "--setenv", "--uid", "--gid", "-M", "--machine", "--description",
            "--working-directory", "-H", "--host", "--on-active", "--on-boot", "--on-startup", "--on-unit-active", "--on-unit-inactive",
            "--on-calendar", "--timer-property", "--path-property", "--socket-property", "--service-type", "--nice", "-C", "--capsule",
        ],
        0,
    ),
    ("flock", &["-w", "--wait", "--timeout", "-E", "--conflict-exit-code"], 1),
    ("coproc", &[], 0),
    ("unbuffer", &[], 0),
    ("chroot", &["--userspec", "--groups"], 1),
    ("strace", &["-o", "-e", "-p", "-s", "-u", "-E", "-a", "-b", "-I", "-O", "-S", "-P", "-X"], 0),
    ("ltrace", &["-o", "-e", "-p", "-s", "-u", "-a", "-n"], 0),
    ("firejail", &[], 0),
    ("torsocks", &["-u", "-p", "-a", "-P"], 0),
    ("proxychains", &["-f"], 0),
    ("proxychains4", &["-f"], 0),
    // Audio wrappers and the launchers of other users and sandboxes: the program behind them is read as a program of the line (voice-audio.md rule 1).
    ("pw-jack", &[], 0),
    ("padsp", &["-n", "-s", "-m", "-M"], 0),
    ("pasuspender", &[], 0),
    ("flatpak-spawn", &["--directory", "--env", "--forward-fd", "--sandbox-expose", "--sandbox-expose-ro"], 0),
    ("runuser", &["-u", "--user", "-g", "--group", "-G", "--supp-group", "-s", "--shell"], 0),
    ("unshare", &["--propagation", "-S", "--setuid", "-G", "--setgid", "--map-user", "--map-group", "--map-users", "--map-groups", "--wd", "--root", "-w"], 0),
    ("dbus-run-session", &["--config-file", "--dbus-daemon"], 0),
    ("systemd-inhibit", &["--what", "--who", "--why", "--mode"], 0),
];

/// The commands that `name` (with the words after it) runs, empty when it is not a wrapper.
pub(super) fn inner<'a>(name: &str, args: &'a [Word]) -> Vec<Inner<'a>> {
    let text = |i: usize| args.get(i).map(|w| w.text.as_str());
    match name {
        "find" => find_exec(args),
        "script" => {
            // `-c CMD`, a cluster holding `c` (`-qc CMD`), `--command CMD`, `--command=CMD`.
            for (i, w) in args.iter().enumerate() {
                let t = w.text.as_str();
                if let Some(body) = t.strip_prefix("--command=") {
                    return vec![Inner::Body(body.to_string())];
                }
                if t == "--command" || (t.starts_with('-') && !t.starts_with("--") && t[1..].contains('c')) {
                    return text(i + 1).map(|b| vec![Inner::Body(b.to_string())]).unwrap_or_default();
                }
            }
            Vec::new()
        }
        _ => {
            let Some((_, values, positional)) = WRAPPERS.iter().find(|(n, _, _)| *n == name) else { return Vec::new() };
            let mut k = 0;
            let mut positional = *positional;
            while let Some(w) = args.get(k) {
                let t = w.text.as_str();
                if t == "--" {
                    k += 1;
                    break;
                }
                // `flock [opts] FILE -c CMD`: `-c` is flock's own only among its options or as the word right after the lock file, never
                // a word of the command (`flock /tmp/l apt-get -c /etc/apt.conf install p` runs apt-get; security review 2 of #309).
                if name == "flock" && (t == "-c" || t == "--command") {
                    return text(k + 1).map(|b| vec![Inner::Body(b.to_string())]).unwrap_or_default();
                }
                if t.starts_with('-') && t.len() > 1 {
                    k += if values.contains(&t) || takes_value_last(t, values) { 2 } else { 1 };
                } else if positional > 0 {
                    positional -= 1;
                    k += 1;
                    if name == "flock" && matches!(text(k), Some("-c" | "--command")) {
                        return text(k + 1).map(|b| vec![Inner::Body(b.to_string())]).unwrap_or_default();
                    }
                } else {
                    break;
                }
            }
            // `coproc NAME { cmd; }`: the name and the brace are not the program.
            if name == "coproc" && text(k + 1) == Some("{") {
                k += 2;
            }
            match args.get(k..) {
                Some(rest) if !rest.is_empty() => vec![Inner::Words(rest)],
                _ => Vec::new(),
            }
        }
    }
}

/// A cluster of short options read as getopt reads it: the first option that takes a value takes the rest of the word, or the next
/// word when it is the cluster's last letter (`strace -fo out P`; `-ofile` holds its value).
fn takes_value_last(t: &str, values: &[&str]) -> bool {
    if t.len() <= 2 || t.starts_with("--") {
        return false;
    }
    let letters: Vec<char> = t[1..].chars().collect();
    letters.iter().position(|c| values.contains(&format!("-{c}").as_str())).is_some_and(|i| i + 1 == letters.len())
}

/// `find ... -exec P {} \;` (also `-execdir`, `-ok`, `-okdir`, ended by `;` or by `+` after `{}`): every command it runs.
fn find_exec(args: &[Word]) -> Vec<Inner<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if matches!(args[i].text.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") {
            let start = i + 1;
            let mut end = start;
            while end < args.len() && !(args[end].text == ";" || (args[end].text == "+" && end > start && args[end - 1].text == "{}")) {
                end += 1;
            }
            if end > start {
                out.push(Inner::Words(&args[start..end]));
            }
            i = end;
        }
        i += 1;
    }
    out
}

/// `env -S "P"` / `env --split-string=P`: the command line `env` splits, with the words after it. `words` start at the program search.
pub(super) fn env_split(words: &[Word]) -> Option<String> {
    // Only an `env` before the program (`echo env -S x` runs echo).
    let program = super::root::program(words).unwrap_or(words.len());
    let at = words[..program.min(words.len())].iter().position(|w| !w.quoted && base(&w.text) == "env")?;
    let rest = &words[at + 1..];
    let mut value = false;
    for (i, w) in rest.iter().enumerate() {
        let t = w.text.as_str();
        if std::mem::take(&mut value) {
            continue;
        }
        if matches!(t, "-u" | "--unset" | "-C" | "--chdir") {
            value = true;
            continue;
        }
        let body = if t == "-S" || t == "--split-string" {
            rest.get(i + 1).map(|b| (b.text.clone(), i + 2))
        } else {
            // `--split-string=BODY` or `-SBODY`: the body is in the same word.
            t.strip_prefix("--split-string=").or_else(|| t.strip_prefix("-S").filter(|b| !b.is_empty())).map(|b| (b.to_string(), i + 1))
        };
        if let Some((mut body, next)) = body {
            for w in rest.get(next..).unwrap_or(&[]) {
                body.push(' ');
                body.push_str(&w.text);
            }
            return Some(body);
        }
        // Past env's options and assignments only: the program ends the search.
        if !t.starts_with('-') && !t.contains('=') {
            return None;
        }
    }
    None
}
