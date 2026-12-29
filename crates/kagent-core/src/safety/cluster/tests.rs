//! The lines that run a cluster program, and those that only name one.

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
        "systemctl status k3s",
        "journalctl -u k3s -n 20",
        "ls *",
        "[ -f kubectl ]",
        "notes --add 'read about kubectl'",
        "mytool --kind flux",
    ]
    .into_iter()
    .filter(|c| reason(c, Some("/tmp")).is_some())
    .collect();
    assert!(asked.is_empty(), "asked for nothing: {asked:#?}");
}

/// The other spellings of the review (M1).
#[test]
fn the_other_spellings_are_found() {
    let missed: Vec<&str> = [
        "microk8s.kubectl delete ns shop",
        "microk8s.helm3 uninstall web",
        "/snap/bin/microk8s.kubectl get pods",
        "rke2 server",
        "$'\\x6bubectl' get pods",
        "$'\\153ubectl' get pods",
        "k$'\\x75'bectl get pods",
        "\"kube\"ctl get pods",
        "/usr/local/bin/kubect? get pods",
        "/usr/local/bin/kub* get pods",
        "/usr/local/bin/[k]ubectl get pods",
        "{kubectl,delete,ns,shop}",
        "/usr/local/bin/{kubectl,x} get pods",
        "kub{e,}ctl get pods",
        "busybox env kubectl get pods",
        "aws-vault exec prod -- kubectl delete ns shop",
        "multipass exec vm -- kubectl get pods",
        "multipass exec vm -- sh -c 'kubectl get pods'",
        "nix run nixpkgs#kubectl -- get pods",
        "npx kubectl get pods",
        "some-launcher /usr/local/bin/kubectl get pods",
        "some-launcher microk8s.kubectl get pods",
    ]
    .into_iter()
    .filter(|c| reason(c, Some("/tmp")).is_none())
    .collect();
    assert!(missed.is_empty(), "not found: {missed:#?}");
}

#[test]
fn a_shell_script_is_read_before_it_runs() {
    let d = tempfile::tempdir().unwrap();
    let put = |name: &str, text: &str| crate::testkit::write_program(d.path().join(name), text);
    put("x.sh", "#!/bin/sh\nset -e\nkubectl delete ns shop\n");
    put("plain.sh", "#!/bin/sh\n# not a word of kubectl here\necho done\n");
    put("big.sh", &format!("#!/bin/sh\n{}kubectl get pods\n", "# filler\n".repeat(20_000)));
    std::fs::create_dir(d.path().join("in")).unwrap();
    put("in/y.sh", "helm uninstall web\n");
    let at = |c: &str| reason(c, d.path().to_str()).is_some();
    let missed: Vec<&str> = ["sh x.sh", "bash -x x.sh now", "bash -eu -o pipefail x.sh", "env A=1 bash x.sh", "sudo sh x.sh", "sh < x.sh", ". ./x.sh", "source x.sh", "./x.sh", "cd in && sh y.sh", "sh in/y.sh", "sh big.sh"].into_iter().filter(|c| !at(c)).collect();
    assert!(missed.is_empty(), "not found: {missed:#?}");
    // A script the same line writes is not there yet: the line that names a cluster program is taken to run it.
    assert!(at("echo 'kubectl get pods' > new.sh; sh new.sh"));
    for fine in ["sh plain.sh", "./plain.sh", "bash missing.sh", "cat x.sh", "ls x.sh"] {
        assert!(!at(fine), "{fine}");
    }
}
