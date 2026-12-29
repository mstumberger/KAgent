//! The kubeconfig files (docs/specs/kubernetes.md section 8, token-guard.md section 1; security work): each holds a sign-in to a cluster, so they
//! are credentials: `read_file` refuses them, a search leaves them out, and a command that reads one is refused in every mode.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use super::{forms, home, Credential};

/// What each of these files is; the redactor knows a kubeconfig by it.
pub(crate) const WHAT: &str = "the sign-in to a Kubernetes cluster";
/// The kubeconfig k3s keeps for root.
const K3S_FILE: &str = "/etc/rancher/k3s/k3s.yaml";

/// The kubeconfig files of `settings.kube`, as absolute paths.
static LISTED: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// The folders of the copies a running call uses (`hold`).
static COPIES: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// How many files of `~/.kube` are named, how deep they are looked for, and how many entries are looked at for it.
const FILES_MAX: usize = 100;
const DEPTH_MAX: usize = 4;
const ENTRIES_MAX: usize = 5_000;
/// kubectl keeps the lists of a cluster's types there: many files, no sign-in.
const LISTS: [&str; 2] = ["cache/discovery", "cache/http"];

/// The daemon says which files the settings list, at its start and after a change; also while Kubernetes is switched off.
pub fn follow(files: Vec<PathBuf>) {
    *LISTED.write().unwrap_or_else(|e| e.into_inner()) = files;
}

/// A copy of a kubeconfig lies in `folder` while a call runs: a credential until `release`.
pub fn hold(folder: &Path) {
    COPIES.write().unwrap_or_else(|e| e.into_inner()).push(folder.to_path_buf());
}

pub fn release(folder: &Path) {
    COPIES.write().unwrap_or_else(|e| e.into_inner()).retain(|f| f != folder);
}

/// Why a file tool does not write `path` (relative to `base`): it is a kubeconfig, or would be one. A changed one points a listed
/// cluster at another server or starts a program; only the owner changes it.
pub fn write_refusal(path: &str, base: &Path) -> Option<String> {
    let at = forms(path, base);
    let hit = at.iter().any(|p| p == Path::new(K3S_FILE)) || credentials(&home()).iter().any(|c| at.iter().any(|p| c.holds(p)));
    hit.then(|| format!("refused: {path} is a kubeconfig, or lies in the folder of them: it says which cluster is reached and with whose sign-in, so no tool writes it, in any permission mode. {}.", super::boundary::INSTEAD))
}

/// `~/.kube` whole (kubectl caches sign-ins under it), the files of `KUBECONFIG`, the listed ones, and the one of k3s where it is
/// installed; each also where its links lead. Only paths are looked at, no file is opened.
pub(super) fn credentials(home: &Path) -> Vec<Credential> {
    let env = std::env::var_os("KUBECONFIG").map(|v| std::env::split_paths(&v).filter(|p| p.is_absolute()).collect()).unwrap_or_default();
    let mut out = files_and_folder(home, env, LISTED.read().unwrap_or_else(|e| e.into_inner()).clone());
    out.extend(COPIES.read().unwrap_or_else(|e| e.into_inner()).iter().map(|path| Credential { path: path.clone(), what: WHAT, folder: true }));
    out
}

fn files_and_folder(home: &Path, env: Vec<PathBuf>, listed: Vec<PathBuf>) -> Vec<Credential> {
    let real = |p: PathBuf| std::fs::canonicalize(&p).ok().filter(|real| *real != p).into_iter().chain([p]);
    let k3s = Some(PathBuf::from(K3S_FILE)).filter(|p| p.parent().is_some_and(Path::exists));
    // The files are named too, so that a search by name meets them (`find ~ -name config -exec cat {} +`) and the redactor knows them.
    let folder = real(home.join(".kube")).flat_map(|path| [Credential::file(path.join("config"), WHAT), Credential { path, what: WHAT, folder: true }]);
    folder.chain(env.into_iter().chain(listed).chain(k3s).chain(files_in(&home.join(".kube"))).flat_map(real).map(|p| Credential::file(p, WHAT))).collect()
}

/// The regular files under `folder`, the nearest first, bounded. A link to a file counts, a link to a folder is not followed.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let (mut out, mut looked) = (Vec::new(), 0);
    let mut level = vec![folder.to_path_buf()];
    for _ in 0..DEPTH_MAX {
        let mut next = Vec::new();
        for dir in level.iter().filter(|d| !LISTS.iter().any(|l| **d == folder.join(l))) {
            // The entries in the order of their names: the redactor compares one list with the next.
            let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).take(ENTRIES_MAX).collect();
            entries.sort();
            for path in entries {
                looked += 1;
                if out.len() >= FILES_MAX || looked > ENTRIES_MAX {
                    return out;
                }
                match std::fs::symlink_metadata(&path).map(|m| m.file_type()) {
                    Ok(t) if t.is_dir() => next.push(path),
                    Ok(_) if path.is_file() => out.push(path),
                    _ => {}
                }
            }
        }
        level = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use crate::tool::{Tool, ToolContext};

    fn reads(command: &str) -> bool {
        boundary::credential_refusal(command, Some("/tmp")).is_some()
    }

    #[test]
    fn the_kube_folder_is_a_credential_with_every_file_in_it() {
        let h = home().display().to_string();
        for file in ["config", "cache/oidc-login/abc", "config.d/prod"] {
            let path = format!("{h}/.kube/{file}");
            assert!(is_credential(&path), "{path}");
            for cmd in [format!("cat {path}"), format!("cat ~/.kube/{file}"), format!("cd ~/.kube && head -c 9 {file}"), format!("cp {path} /tmp/x"), format!("base64 < {path}"), format!("kubectl --kubeconfig {path} get pods")] {
                assert!(reads(&cmd), "{cmd}");
            }
        }
        for cmd in ["cp -r ~ /tmp/x", "tar czf /tmp/x.tgz ~", "grep -r token ~/.kube", "find ~ -name config -exec cat {} +", "docker run -v ~/.kube:/k alpine cat /k/config", "python3 -c \"print(open(Path.home() / '.kube' / 'config').read())\""] {
            assert!(reads(cmd), "{cmd}");
        }
        assert!(!reads("ls -la ~/.kube") && !reads("grep -rn TODO ~/projects"));
        assert!(!is_credential(&format!("{h}/.kubernetes/notes")) && !reads("cat /tmp/kube.txt") && !reads("kubectl get pods"));
    }

    #[test]
    fn a_listed_file_and_the_file_its_link_ends_at_are_credentials() {
        let d = tempfile::tempdir().unwrap();
        let real = d.path().join("real.yaml");
        std::fs::write(&real, "x").unwrap();
        let link = d.path().join("link.yaml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let from_env = d.path().join("env.yaml");
        let all = files_and_folder(Path::new("/home/o"), vec![from_env.clone()], vec![link.clone()]);
        let real = std::fs::canonicalize(&real).unwrap();
        for p in [&link, &real, &from_env, &PathBuf::from("/home/o/.kube/config")] {
            assert!(all.iter().any(|c| c.holds(p)), "{}", p.display());
        }
        assert!(!all.iter().any(|c| c.holds(&d.path().join("other.yaml"))));
    }

    /// Named one by one, for the redactor and for a search by name; bounded, and without the lists kubectl keeps of a cluster's types.
    #[test]
    fn the_files_in_the_folder_are_named_and_bounded() {
        let d = tempfile::tempdir().unwrap();
        let kube = d.path().join(".kube");
        for dir in ["cache/oidc-login", "cache/discovery/h_6443", "config.d", "a/b/c/d/e/f"] {
            std::fs::create_dir_all(kube.join(dir)).unwrap();
        }
        for file in ["prod.yaml", "config.d/lab", "cache/oidc-login/abc", "cache/discovery/h_6443/servergroups.json", "a/b/c/d/e/f/deep"] {
            std::fs::write(kube.join(file), "x").unwrap();
        }
        std::os::unix::fs::symlink("/etc", kube.join("out")).unwrap();
        let named = || files_and_folder(d.path(), Vec::new(), Vec::new()).into_iter().filter(|c| !c.folder).map(|c| c.path).collect::<Vec<_>>();
        let all = named();
        for file in ["config", "prod.yaml", "config.d/lab", "cache/oidc-login/abc"] {
            assert!(all.contains(&kube.join(file)), "{file}: {all:?}");
        }
        assert!(!all.iter().any(|p| p.ends_with("servergroups.json") || p.ends_with("deep") || p.starts_with("/etc")), "{all:?}");
        for i in 0..500 {
            std::fs::write(kube.join(format!("config.d/{i}")), "x").unwrap();
        }
        assert!(named().len() < 200 && named().contains(&kube.join("prod.yaml")), "{}", named().len());
    }

    #[tokio::test]
    async fn what_the_settings_list_is_refused_to_the_file_tool_and_to_the_shell() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("home-cluster.yaml");
        std::fs::write(&file, "token: MARKER").unwrap();
        follow(vec![file.clone()]);
        let path = file.display().to_string();
        let ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 24_000);
        let out = crate::tools::files::ReadFile::new().call(serde_json::json!({"path": path}), ctx).await;
        let text = out.map_or_else(|e| e.to_string(), |o| o.content);
        assert!(text.contains("refused") && !text.contains("MARKER"), "{text}");
        assert!(reads(&format!("cat {path}")));
        follow(Vec::new());
        assert!(!is_credential(&path), "the list is followed");
    }
}
