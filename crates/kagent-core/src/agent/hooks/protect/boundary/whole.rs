//! A folder that holds a credential, taken whole (token-guard.md section 2): searched, copied, packed, linked, moved, mounted into a
//! container, or handed on by `find`. For a copy, a pack, a link and a mount a folder above it counts too.

use std::path::PathBuf;

use super::super::{forms, waiting_captures, Credential};
use super::pattern::{covers, ends_as, glob, patterns, unresolved, ANY, GLOB};
use super::{braces, NAMES_ONLY};
use crate::safety::shape::{Cmd, Line};

/// Programs that take whole folders, or make another way into one.
const FOLDERS: &[&str] = &[
    "grep", "egrep", "fgrep", "rg", "ag", "ack", "tar", "zip", "7z", "7za", "cp", "rsync", "scp", "sftp", "mv", "ln", "mount", "bindfs", "diff", "cpio", "rclone", "restic", "borg", "install",
];
/// Copying programs whose last operand is where the copy goes.
const INTO: &[&str] = &["cp", "mv", "ln", "rsync", "scp", "install", "mount", "bindfs", "rclone"];
const CONTAINERS: &[&str] = &["docker", "podman", "nerdctl", "kubectl"];
/// Programs that are given names and show nothing of what is in the files.
const HARMLESS: &[&str] = &["rm", "rmdir", "unlink", "chmod", "chown", "touch", "file", "wc"];
const SEARCHES: &[&str] = &["grep", "egrep", "fgrep", "rg", "ag"];

/// The credential in a folder that `c` takes whole. `search`: the paths of a `grep`.
pub(super) fn taken(c: &Cmd, line: &Line, texts: &[String], search: Option<Vec<String>>, bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    let name = c.name.as_str();
    if name == "find" {
        return found(c, line, texts, bases, list);
    }
    if CONTAINERS.contains(&name) || name == "bwrap" {
        return mounted(name, texts).iter().find_map(|t| holds(t, true, bases, list));
    }
    if !(FOLDERS.contains(&name) || line.fed && NAMES_ONLY.contains(&name)) {
        return None;
    }
    let (named, above) = match search {
        Some(paths) => (paths, false),
        None => (sources(name, texts), whole(name, texts)),
    };
    named.iter().find_map(|t| holds(t, above, bases, list))
}

/// Whether an option cluster of `texts` (`-ar`) holds one of `letters`, or one of the `long` options stands there.
fn option(texts: &[String], letters: &[char], long: &[&str]) -> bool {
    texts.iter().any(|t| long.contains(&t.as_str()) || (t.starts_with('-') && !t.starts_with("--") && t.contains(letters)))
}

/// Whether the program goes into the folders below the one it is given, to copy or show another way into them.
fn whole(name: &str, texts: &[String]) -> bool {
    match name {
        "cp" | "scp" | "rsync" => option(texts, &['r', 'R', 'a'], &["--recursive", "--archive"]),
        "zip" => option(texts, &['r', 'R'], &["--recurse-paths"]),
        // A search shows the lines it finds; the redactor stands behind it.
        "grep" | "egrep" | "fgrep" | "rg" | "ag" | "ack" | "diff" | "install" | "sftp" | "cpio" => false,
        n => !NAMES_ONLY.contains(&n),
    }
}

/// What the program reads: its operands, without the target of a copy and without what an unpacking or a restore names.
fn sources(name: &str, texts: &[String]) -> Vec<String> {
    let first = texts.first().map(String::as_str).unwrap_or("");
    let verb = texts.iter().find(|t| !t.starts_with('-')).map(String::as_str).unwrap_or("");
    let reads = match name {
        // `tar xf`, `tar -tvf`; anything that is not surely an unpacking counts as packing.
        "tar" => {
            let mode = |t: &str| t.contains(['x', 't']) && !t.contains(['c', 'r', 'u', 'A']);
            !((!first.starts_with("--") && mode(first.split('=').next().unwrap_or(""))) || texts.iter().any(|t| matches!(t.as_str(), "--extract" | "--get" | "--list")))
        }
        "7z" | "7za" => !matches!(verb, "x" | "e" | "l" | "t"),
        "restic" => texts.iter().any(|t| t == "backup"),
        "borg" => texts.iter().any(|t| t == "create"),
        _ => true,
    };
    if !reads {
        return Vec::new();
    }
    // The value of an option that names a target or a starting folder (`-t`, `-C`) is read by nobody.
    let value = |i: usize| i > 0 && (matches!(texts[i - 1].as_str(), "--target-directory" | "--directory") || (texts[i - 1] == "-t" && name != "tar") || (texts[i - 1] == "-C" && name == "tar"));
    let into = texts.iter().enumerate().any(|(i, t)| (value(i) && name != "tar") || t.starts_with("--target-directory="));
    let mut out: Vec<String> = texts.iter().enumerate().filter(|(i, t)| !value(*i) && !t.starts_with('-')).map(|(_, t)| t.clone()).collect();
    if INTO.contains(&name) && !into {
        if out.len() > 1 {
            out.pop();
        } else if name == "mount" {
            out.clear();
        }
    }
    out
}

/// The folders of this machine that a container or a sandbox shows under another name, or that are copied into one.
fn mounted(name: &str, texts: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, t) in texts.iter().enumerate() {
        let before = if i > 0 { texts[i - 1].as_str() } else { "" };
        if name == "bwrap" {
            if before.contains("bind") && before.starts_with("--") && texts.get(i + 1).is_some_and(|to| to != t) {
                out.push(t.clone());
            }
            continue;
        }
        let short = before.starts_with('-') && !before.starts_with("--") && before.ends_with('v');
        let volume = if short || before == "--volume" { Some(t.as_str()) } else { t.strip_prefix("--volume=").or_else(|| t.strip_prefix("-v").filter(|v| !v.is_empty())) };
        out.extend(volume.and_then(|v| v.split(':').next()).map(String::from));
        let mount = if before == "--mount" { Some(t.as_str()) } else { t.strip_prefix("--mount=") };
        out.extend(mount.into_iter().flat_map(|m| m.split(',')).filter_map(|p| p.strip_prefix("source=").or_else(|| p.strip_prefix("src="))).map(String::from));
    }
    if texts.first().is_some_and(|t| t == "cp") {
        out.extend(sources("cp", &texts[1..]));
    }
    // `data:/var/lib/x` is a volume by its name, no folder.
    out.retain(|t| t.contains('/') || t.starts_with(['.', '~']));
    out
}

/// The credential that lies in the folder `text` names; `above`: or in any folder under it.
fn holds(text: &str, above: bool, bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    let depth = if above { usize::MAX } else { 1 };
    braces(text).iter().find_map(|t| {
        if unresolved(t) {
            if let Some(c) = list.iter().filter(|c| !c.folder).find(|c| c.path.parent().is_some_and(|dir| ends_as(t, dir, 2))) {
                return Some(c.clone());
            }
        }
        // A name built when it runs says no folder.
        if t.starts_with(ANY) {
            return None;
        }
        bases.iter().filter(|b| !b.to_string_lossy().contains(ANY)).find_map(|b| list.iter().find(|c| depth_under(t, b, c).is_some_and(|d| d <= depth)).cloned())
    })
}

/// How many names below the folder `text` the credential lies (1: directly in it); `None`: not under it. Of a folder of credentials it is
/// the files in it that are read, one name further down: a search of the home folder is not one of `~/.kube`.
fn depth_under(text: &str, base: &std::path::Path, c: &Credential) -> Option<usize> {
    let globbed = text.contains(GLOB) || base.to_string_lossy().contains(GLOB);
    let folders = if globbed { patterns(text, base) } else { forms(text, base) };
    c.path.ancestors().enumerate().skip(1).find(|(_, dir)| folders.iter().any(|f| if globbed { covers(f, dir) } else { f == dir })).map(|(i, _)| i + usize::from(c.folder))
}

/// The programs that get the names `find` prints or runs with, as far as the line says.
fn takers(c: &Cmd, line: &Line) -> Vec<String> {
    let last = |t: &str| t.rsplit('/').next().unwrap_or(t).to_string();
    let mut out: Vec<String> = c.args.windows(2).filter(|w| matches!(w[0].text.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir")).map(|w| last(&w[1].text)).collect();
    if line.fed {
        let handed = |c: &&Cmd| matches!(c.name.as_str(), "read" | "mapfile" | "readarray" | "cpio" | "parallel") || c.before.iter().any(|w| matches!(last(&w.text).as_str(), "xargs" | "parallel"));
        out.extend(line.cmds.iter().filter(handed).map(|c| c.name.clone()));
    }
    if c.sub {
        out.extend(line.cmds.iter().filter(|o| !o.sub).map(|o| o.name.clone()));
    }
    out.retain(|n| !NAMES_ONLY.contains(&n.as_str()) && !HARMLESS.contains(&n.as_str()));
    out
}

/// `find ~ -name token -exec cat {} +`: a credential under one of its folders that its patterns do not leave out, for a program that reads.
fn found(c: &Cmd, line: &Line, texts: &[String], bases: &[PathBuf], list: &[Credential]) -> Option<Credential> {
    let readers = takers(c, line);
    if readers.is_empty() {
        return None;
    }
    let searches = readers.iter().all(|r| SEARCHES.contains(&r.as_str()));
    let mut roots: Vec<String> = texts.iter().skip_while(|t| matches!(t.as_str(), "-H" | "-L" | "-P")).take_while(|t| !t.starts_with(['-', '!', '('])).flat_map(|t| braces(t)).collect();
    if roots.is_empty() {
        roots.push(".".into());
    }
    // What is turned around or cut away is not judged: every file counts then.
    let plain = !texts.iter().any(|t| matches!(t.as_str(), "!" | "-not" | "-prune" | "-regex" | "-iregex"));
    let chars = |t: &str| t.to_lowercase().chars().collect::<Vec<char>>();
    let names: Vec<Vec<char>> = texts.windows(2).filter(|w| plain && matches!(w[0].as_str(), "-name" | "-iname" | "-path" | "-ipath" | "-wholename" | "-iwholename")).map(|w| chars(&w[1])).collect();
    let deepest = texts.windows(2).find(|w| w[0] == "-maxdepth").and_then(|w| w[1].parse::<usize>().ok()).unwrap_or(usize::MAX);
    let matches = |c: &Credential| {
        let (whole, name) = (chars(&c.path.to_string_lossy()), chars(&c.path.file_name().unwrap_or_default().to_string_lossy()));
        names.iter().any(|p| glob(p, &name) || glob(p, &whole))
    };
    let at = |c: &Credential| roots.iter().filter(|r| !r.starts_with(ANY)).flat_map(|r| bases.iter().filter(|b| !b.to_string_lossy().contains(ANY)).filter_map(move |b| depth_under(r, b, c))).min();
    list.iter().find(|c| at(c).is_some_and(|d| d <= deepest && if names.is_empty() { d == 1 || !searches } else { matches(c) })).cloned()
}

/// A waiting capture in a folder of the memory that is read as a whole.
pub(super) fn holds_capture(text: &str, bases: &[PathBuf]) -> Option<Credential> {
    let memory = super::super::memory_folder();
    let named: Vec<(bool, PathBuf)> = bases
        .iter()
        .flat_map(|b| {
            let globbed = text.contains(GLOB) || b.to_string_lossy().contains(GLOB);
            (if globbed { patterns(text, b) } else { forms(text, b) }).into_iter().map(move |p| (globbed, p))
        })
        .filter(|(globbed, p)| *globbed || p.starts_with(&memory))
        .collect();
    if named.is_empty() || !memory.is_dir() {
        return None;
    }
    let waiting = waiting_captures(&memory);
    waiting.iter().find(|f| f.ancestors().take_while(|a| a.starts_with(&memory)).any(|a| named.iter().any(|(globbed, n)| if *globbed { covers(n, a) } else { n == a }))).map(|f| Credential::capture(f))
}
