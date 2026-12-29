//! A command line that runs a cluster program (docs/specs/kubernetes.md section 8; security work): `kubectl`, `helm`, `k9s` and their like can
//! change or empty a cluster and print its Secrets, so such a line asks every time, in every mode, and never runs where nobody watches.
//! It holds whether or not the `kube` tool is switched on. Read on the parsed command: behind wrappers and unknown launchers, in `sh -c` and
//! `$(...)`, by an absolute path, through a link, by a wildcard or braces, in the code given to an interpreter, and in a shell script the
//! line runs (`script`). Naming a program (`echo kubectl`, `man kubectl`) is not running it. What is not seen stands in the spec, section 14.

use std::path::{Path, PathBuf};

use super::{handed, shape};
use crate::agent::hooks::protect::boundary::{braces, decode, glob};

mod script;

/// The programs that reach a cluster, by base name (class L of the allow list, allow-list.md section 4).
pub const PROGRAMS: &[&str] = &[
    "kubectl", "oc", "helm", "helm3", "k9s", "k3s", "kubectx", "kubens", "kustomize", "flux", "argocd", "kind", "minikube", "k3d", "k0s",
    "microk8s", "kubecolor", "kubeadm", "helmfile", "stern", "eksctl", "crictl", "rke2",
];
/// Any ending: `kubectl-neat` (a plugin), `kubectl1.31`.
pub const FAMILIES: &[&str] = &["kubectl"];

/// Of these the name is an ordinary word too: as an argument it says nothing.
const ORDINARY: &[&str] = &["kind", "flux", "stern"];

/// The names that mean a cluster program also inside code, as words of their own.
const PLAIN: &[&str] = &["kubectl", "helm", "helm3", "k9s", "k3s", "rke2", "microk8s", "minikube"];

/// Programs outside `handed::KNOWN` whose arguments are units, files or names, never a program they start.
const TAKES_NAMES: &[&str] = &["systemctl", "service", "rm", "rmdir", "unlink", "shred", "kill", "pkill", "killall", "ldd", "sha1sum", "sha512sum", "yq", "gpg", "zypper", "apk", "dpkg-query"];

/// Programs that run, copy or rename the program an argument names, and are not unwrapped by `programs`.
const CARRIERS: &[&str] = &[
    "alias", "at", "batch", "cp", "distrobox", "docker", "entr", "expect", "find", "fd", "fdfind", "flatpak", "install", "kitty", "konsole", "ln", "mv", "nerdctl", "npx", "parallel", "podman",
    "screen", "script", "snap", "socat", "ssh", "systemd-run", "tmux", "toolbox", "unbuffer", "xterm",
];

/// Programs that give a file another name.
const COPIERS: &[&str] = &["cp", "install", "ln", "mv", "alias"];

/// The reason on the card.
pub const REASON: &str = "a cluster command: asks every time. The kube tool reads clusters without asking.";

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Whether `name` (a base name) is a cluster program, also as a part of a dotted name (`microk8s.kubectl`).
pub fn is_program(name: &str) -> bool {
    FAMILIES.iter().any(|f| name.starts_with(f)) || name.split('.').any(|part| PROGRAMS.contains(&part))
}

/// The card's reason when `command`, run in `cwd`, runs a cluster program; else none.
pub fn reason(command: &str, cwd: Option<&str>) -> Option<String> {
    let mut readings = shape::variants(command, &[]);
    readings.push(command.to_string());
    if command.contains("$'") {
        readings.push(ansi_decoded(command));
    }
    readings.iter().any(|line| runs(line, cwd)).then(|| REASON.to_string())
}

/// `reason` for a text typed into a terminal of the owner's, where `k` is the usual alias for kubectl.
pub fn typed_reason(text: &str) -> Option<String> {
    reason(text, None).or_else(|| super::programs(text).iter().any(|p| p.name == "k").then(|| REASON.to_string()))
}

/// `$'\x6bubectl'` as the shell reads it: decoded, in plain quotes.
fn ansi_decoded(command: &str) -> String {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\$'((?:[^'\\]|\\.)*)'").expect("static"));
    RE.replace_all(command, |c: &regex::Captures| format!("'{}'", decode(&c[1]).replace('\'', "'\\''"))).into_owned()
}

fn runs(line: &str, cwd: Option<&str>) -> bool {
    let parsed = super::programs(line);
    let shaped = shape::line(line);
    // `command -v kubectl` looks the program up; it has no argument then, so nothing more can hide behind it.
    let looked_up = |p: &super::Program| p.args.is_empty() && p.prefixes.iter().any(|x| x == "command") && ["command -v ", "command -V "].iter().any(|c| line.contains(c));
    let asked_where = |c: &shape::Cmd| c.args.is_empty() && c.before.windows(2).any(|w| w[0].text == "command" && matches!(w[1].text.as_str(), "-v" | "-V"));
    parsed.iter().filter(|p| !looked_up(p)).any(|p| by_name_or_link(&p.name, &p.written, cwd) || p.prefixes.iter().any(|x| is_program(x)) || in_arguments(&p.name, p.args.iter().map(String::as_str)))
        || shaped.cmds.iter().filter(|c| !asked_where(c)).any(|c| by_name_or_link(&c.name, &c.name, cwd) || in_arguments(&c.name, c.args.iter().map(|w| w.text.as_str()).chain(c.inputs.iter().map(String::as_str))))
        // A copy or a link of the program whose path is found when the line runs (`cp $(which kubectl) /tmp/k`).
        || (parsed.iter().any(|p| COPIERS.contains(&p.name.as_str())) && parsed.iter().any(|p| matches!(p.name.as_str(), "which" | "command" | "type" | "whereis") && p.args.iter().any(|a| is_program(base(a)))))
        || parsed.iter().any(|p| launches(&p.name, &p.args))
        || script::runs(line, &parsed, &shaped, cwd)
        // The program is built when the line runs (`$(which kubectl) get`, `$K get`): the line that names one is taken to run it.
        || (parsed.iter().any(|p| p.name.is_empty() || p.name.contains('$')) && mentions(line))
}

fn by_name_or_link(name: &str, written: &str, cwd: Option<&str>) -> bool {
    [name, written].iter().any(|w| can_be_program(w)) || targets(written, cwd).iter().any(|t| t.file_name().and_then(|n| n.to_str()).is_some_and(is_program))
}

/// Whether the word of a program is a cluster program, or can become one: braces written out, a wildcard matched against their names.
fn can_be_program(word: &str) -> bool {
    braces(word).iter().any(|w| is_program(base(w)) || matches_one(base(w), 1))
}

/// Whether a wildcard with at least `letters` letters covers the name of a cluster program.
fn matches_one(name: &str, letters: usize) -> bool {
    let pattern: Vec<char> = name.chars().collect();
    name.contains(['*', '?', '[', '\u{1}']) && name.chars().filter(|c| c.is_alphanumeric()).count() >= letters && PROGRAMS.iter().any(|p| glob(&pattern, &p.chars().collect::<Vec<char>>()))
}

/// A program KAgent does not know that is given a cluster program as a word of its own (`aws-vault exec prod -- kubectl get pods`).
fn launches(name: &str, args: &[String]) -> bool {
    !name.is_empty() && !handed::known(name) && !TAKES_NAMES.contains(&name) && args.iter().any(|a| !a.contains(char::is_whitespace) && carries(a))
}

/// The files a program's word leads to, links resolved: the path as written (from the working folder), or the name on `PATH`.
fn targets(written: &str, cwd: Option<&str>) -> Vec<PathBuf> {
    let candidates: Vec<PathBuf> = if written.is_empty() {
        Vec::new()
    } else if written.contains('/') {
        let path = match written.strip_prefix("~/") {
            Some(rest) => crate::agent::hooks::protect::home().join(rest),
            None => PathBuf::from(written),
        };
        vec![cwd.map_or(path.clone(), |c| Path::new(c).join(&path))]
    } else {
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).map(|d| d.join(written)).collect()).unwrap_or_default()
    };
    candidates.iter().filter_map(|p| std::fs::canonicalize(p).ok()).collect()
}

/// An argument that hands a cluster program to a program which runs it: an interpreter's code, or a carrier's word.
fn in_arguments<'a>(name: &str, mut args: impl Iterator<Item = &'a str>) -> bool {
    let name = base(name);
    if shape::is_interpreter(name) || matches!(name, "awk" | "gawk" | "mawk" | "nawk") {
        return args.any(mentions);
    }
    CARRIERS.contains(&name) && args.any(carries)
}

/// `k=kubectl` of an alias, `bitnami/kubectl:1.31` of a container, `nixpkgs#kubectl` of nix.
fn carries(arg: &str) -> bool {
    arg.split([' ', '=', '\'', '"', ';', '#']).flat_map(braces).any(|w| {
        let name = base(&w).split([':', '@']).next().unwrap_or("");
        is_carried(name) || name.rsplit('.').next().is_some_and(is_carried) || matches_one(name, 3)
    })
}

fn is_carried(word: &str) -> bool {
    (PROGRAMS.contains(&word) && !ORDINARY.contains(&word)) || FAMILIES.iter().any(|f| word.strip_prefix(f).is_some_and(|rest| rest.starts_with(['-', '1', '.']) && !rest.contains(".y") && !rest.contains(".md")))
}

/// The text names a cluster program as a word of its own.
fn mentions(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')).any(|w| PLAIN.contains(&w))
}

#[cfg(test)]
mod tests;
