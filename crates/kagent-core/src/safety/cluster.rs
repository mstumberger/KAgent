//! A command line that runs a cluster program (docs/specs/kubernetes.md section 8; security work): `kubectl`, `helm`, `k9s` and their like can
//! change or empty a cluster and print its Secrets, so such a line asks every time, in every mode, and never runs where nobody watches.
//! It holds whether or not the `kube` tool is switched on. Read on the parsed command: behind wrappers, in `sh -c` and `$(...)`, by an
//! absolute path, through a link, and in the code given to an interpreter. Naming a program (`echo kubectl`, `man kubectl`) is not running
//! it. Not seen (the spec says so): a script file, a renamed copy, a client library, the cluster's API called with `curl`.

use std::path::{Path, PathBuf};

use super::shape;

/// The programs that reach a cluster, by base name (class L of the allow list, allow-list.md section 4).
pub const PROGRAMS: &[&str] = &[
    "kubectl", "oc", "helm", "helm3", "k9s", "k3s", "kubectx", "kubens", "kustomize", "flux", "argocd", "kind", "minikube", "k3d", "k0s",
    "microk8s", "kubecolor", "kubeadm", "helmfile", "stern", "eksctl", "crictl",
];
/// Any ending: `kubectl-neat` (a plugin), `kubectl1.31`.
pub const FAMILIES: &[&str] = &["kubectl"];

/// The names that mean a cluster program also inside code or an argument; the others are ordinary words (`kind`, `flux`).
const PLAIN: &[&str] = &["kubectl", "helm", "k9s", "k3s"];

/// Programs that run, copy or rename the program an argument names, and are not unwrapped by `programs`.
const CARRIERS: &[&str] = &[
    "alias", "at", "batch", "cp", "distrobox", "docker", "entr", "expect", "find", "fd", "fdfind", "flatpak", "install", "kitty", "konsole", "ln", "mv", "nerdctl", "parallel", "podman",
    "screen", "script", "snap", "socat", "ssh", "systemd-run", "tmux", "toolbox", "unbuffer", "xterm",
];

/// Programs that give a file another name.
const COPIERS: &[&str] = &["cp", "install", "ln", "mv", "alias"];

/// The reason on the card.
pub const REASON: &str = "a cluster command: asks every time. The kube tool reads clusters without asking.";

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Whether `name` (a base name) is a cluster program.
pub fn is_program(name: &str) -> bool {
    PROGRAMS.contains(&name) || FAMILIES.iter().any(|f| name.starts_with(f))
}

/// The card's reason when `command`, run in `cwd`, runs a cluster program; else none.
pub fn reason(command: &str, cwd: Option<&str>) -> Option<String> {
    let mut readings = shape::variants(command, &[]);
    readings.push(command.to_string());
    readings.iter().any(|line| runs(line, cwd)).then(|| REASON.to_string())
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
        // The program is built when the line runs (`$(which kubectl) get`, `$K get`): the line that names one is taken to run it.
        || (parsed.iter().any(|p| p.name.is_empty() || p.name.contains('$')) && mentions(line))
}

fn by_name_or_link(name: &str, written: &str, cwd: Option<&str>) -> bool {
    is_program(base(name)) || targets(written, cwd).iter().any(|t| t.file_name().and_then(|n| n.to_str()).is_some_and(is_program))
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
    // `k=kubectl` of an alias, `bitnami/kubectl:1.31` of a container.
    CARRIERS.contains(&name) && args.any(|a| a.split([' ', '=', '\'', '"', ';']).any(|w| is_carried(base(w).split([':', '@']).next().unwrap_or(""))))
}

fn is_carried(word: &str) -> bool {
    PLAIN.contains(&word) || word == "oc" || FAMILIES.iter().any(|f| word.strip_prefix(f).is_some_and(|rest| rest.starts_with(['-', '1', '.']) && !rest.contains(".y") && !rest.contains(".md")))
}

/// The text names a cluster program as a word of its own.
fn mentions(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')).any(|w| PLAIN.contains(&w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_runs_a_cluster_program_is_found_however_it_is_reached() {
        let missed: Vec<&str> = [
            "kubectl get pods",
            "kubectl delete ns shop",
            "/usr/local/bin/kubectl get pods",
            "env kubectl get pods",
            "env -i A=1 kubectl get pods",
            "env -S 'kubectl get pods'",
            "KUBECONFIG=/tmp/x kubectl get pods",
            "sudo kubectl get pods",
            "sudo -u root k3s kubectl get pods",
            "k3s kubectl get pods",
            "sh -c \"kubectl get pods\"",
            "bash -lc 'cd /tmp && helm uninstall web'",
            "echo $(kubectl get secret x -o yaml)",
            "echo `kubectl get pods`",
            "cat <(kubectl get pods)",
            "ls; kubectl get pods",
            "true && oc get pods | grep web",
            "cat pods.yaml | kubectl apply -f -",
            "helm upgrade web ./chart",
            "k9s",
            "timeout 5 kubectl get pods",
            "nohup kubectl port-forward svc/web 8080:80 &",
            "watch kubectl get pods",
            "echo web | xargs kubectl delete pod",
            "find . -name '*.yaml' -exec kubectl apply -f {} ;",
            "ku\"bect\"l get pods",
            "\\kubectl get pods",
            "echo 'kubectl get pods' | sh",
            "bash <<< 'kubectl get pods'",
            "bash <<'EOF'\nkubectl get pods\nEOF",
            "K=kubectl; $K get pods",
            "$(which kubectl) get pods",
            "kubectl-neat get pods",
            "python3 -c \"import subprocess; subprocess.run(['kubectl', 'get', 'pods'])\"",
            "python3 <<'EOF'\nimport os\nos.system('kubectl get pods')\nEOF",
            "ssh host kubectl get pods",
            "docker run --rm bitnami/kubectl:1.31 get pods",
            "ln -s /usr/local/bin/kubectl /tmp/k",
            "cp $(which kubectl) /tmp/k",
            "alias k=kubectl",
            "if true; then kubectl get pods; fi",
            "exec kubectl get pods",
            "command -v kubectl && kubectl get pods",
            "command kubectl get pods",
        ]
        .into_iter()
        .filter(|c| reason(c, Some("/tmp")).is_none())
        .collect();
        assert!(missed.is_empty(), "not found: {missed:#?}");
    }

    #[test]
    fn a_link_is_judged_by_the_program_it_ends_at() {
        let d = tempfile::tempdir().unwrap();
        for name in ["kubectl", "other"] {
            crate::testkit::write_program(d.path().join(name), "#!/bin/sh\n");
        }
        for (link, to) in [("k", "kubectl"), ("o", "other")] {
            std::os::unix::fs::symlink(d.path().join(to), d.path().join(link)).unwrap();
        }
        let at = |c: &str| reason(c, d.path().to_str()).is_some();
        assert!(at("./k get pods") && at(&format!("{}/k get pods", d.path().display())) && at("env ./k get pods"));
        assert!(!at("./o get pods"));
    }

    #[test]
    fn naming_a_cluster_program_is_not_running_it() {
        let asked: Vec<&str> = [
            "echo kubectl",
            "man kubectl",
            "which kubectl",
            "command -v kubectl",
            "ls -l /usr/local/bin/kubectl",
            "grep -rn kubectl docs",
            "git commit -m 'kubectl asks every time'",
            "cat docs/kubectl.md",
            "apt show kubectl",
            "cp kubectl.yaml /tmp/",
            "find . -name 'kubectl*.md'",
            "cargo test kubectl",
            "echo 'be kind'",
            "docker ps",
            "sed -n 1,20p helm/values.yaml",
        ]
        .into_iter()
        .filter(|c| reason(c, Some("/tmp")).is_some())
        .collect();
        assert!(asked.is_empty(), "asked for nothing: {asked:#?}");
    }
}
