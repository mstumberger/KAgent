//! The fixes of the security review of the setup (plans/review-llama-setup-1.md): the fetched program runs from its own folder with an
//! empty environment, the trust walk, the open archive, room on the disk, the swap of a build. Fakes and temporary folders only.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::prove;
use crate::local_models::tests::rig;

/// A fake `llama-server` that records its current folder and its environment, one block per run, in `rec`.
fn recorder(dir: &Path) -> (PathBuf, PathBuf) {
    let rec = dir.join("rec.txt");
    let bin = dir.join("llama-server");
    let body = format!("#!/bin/sh\necho \"ARGS $*\" >> '{rec}'\necho \"CWD $(pwd -P)\" >> '{rec}'\nenv | sed 's/^/ENV /' >> '{rec}'\necho 'version: 20001 (x)'\necho 'CUDA0: fake (1 MiB, 1 MiB free)'\n", rec = rec.display());
    kagent_core::testkit::write_program(&bin, body);
    (bin, rec)
}

/// The blocks of `rec`: (arguments, current folder, names of the environment).
fn runs(rec: &Path) -> Vec<(String, String, Vec<String>)> {
    let text = std::fs::read_to_string(rec).unwrap();
    let mut out: Vec<(String, String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(a) = line.strip_prefix("ARGS ") {
            out.push((a.into(), String::new(), Vec::new()));
        } else if let Some(c) = line.strip_prefix("CWD ") {
            out.last_mut().unwrap().1 = c.into();
        } else if let Some(e) = line.strip_prefix("ENV ") {
            out.last_mut().unwrap().2.push(e.split('=').next().unwrap().to_string());
        }
    }
    out
}

fn only_allowed(names: &[String]) {
    for n in names {
        let ok = crate::coders::env::ALLOW.contains(&n.as_str()) || ["TERM", "NO_COLOR", "PWD", "SHLVL", "_", "OLDPWD"].contains(&n.as_str());
        assert!(ok, "{n} is in the environment of the fetched program");
    }
}

#[test]
fn the_environment_is_the_router_allow_list_and_never_a_loader_variable() {
    let vars = ["LD_PRELOAD", "LD_LIBRARY_PATH", "GGML_BACKEND_PATH", "LLAMA_ARG_MODEL", "KAGENT_TOKEN", "HOME", "PATH"].map(|k| (k.to_string(), "x".to_string()));
    let names: Vec<String> = prove::env_of(vars).into_iter().map(|(k, _)| k).collect();
    for bad in ["LD_PRELOAD", "LD_LIBRARY_PATH", "GGML_BACKEND_PATH", "LLAMA_ARG_MODEL", "KAGENT_TOKEN"] {
        assert!(!names.iter().any(|n| n == bad), "{bad}");
    }
    assert!(names.iter().any(|n| n == "PATH"));
}

#[tokio::test]
async fn the_proof_and_the_help_run_in_the_build_folder_with_only_the_allowed_environment() {
    let r = rig(None, 8000).await;
    let build = r._dir.path().join("build");
    std::fs::create_dir(&build).unwrap();
    let (bin, rec) = recorder(&build);
    prove::prove(&bin, 20001, super::Backend::Cuda128).await.unwrap();
    let help = r.lm.llama_help(&bin).await;
    assert!(help.contains("version: 20001"), "the help text is returned");
    let real = std::fs::canonicalize(&build).unwrap().display().to_string();
    let all = runs(&rec);
    let args: Vec<&str> = all.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(args, ["--version", "--list-devices", "--help"]);
    for (arg, cwd, env) in &all {
        assert_eq!(cwd, &real, "{arg} runs in the build folder, not the daemon's working folder");
        assert_ne!(cwd, &std::env::current_dir().unwrap().display().to_string());
        only_allowed(env);
        assert!(!env.iter().any(|n| n.starts_with("CARGO") || n.starts_with("LD_") || n.starts_with("KAGENT")), "{arg}: {env:?}");
    }
}

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|s| s.rsplit_once(')').and_then(|(_, r)| r.split_whitespace().next().map(|st| st != "Z"))).unwrap_or(false)
}

#[tokio::test]
async fn a_timeout_kills_the_whole_process_group_of_the_proof() {
    let dir = tempfile::tempdir().unwrap();
    let (me, child) = (dir.path().join("me.pid"), dir.path().join("child.pid"));
    let bin = dir.path().join("llama-server");
    kagent_core::testkit::write_program(&bin, format!("#!/bin/sh\necho $$ > '{}'\nsleep 300 &\necho $! > '{}'\nwait\n", me.display(), child.display()));
    let e = prove::run_args_within(&bin, &["--version"], 1024, Duration::from_millis(800)).await.unwrap_err();
    assert!(e.contains("was stopped"), "{e}");
    let pid = |f: &Path| std::fs::read_to_string(f).unwrap().trim().parse::<u32>().unwrap();
    let (a, b) = (pid(&me), pid(&child));
    for _ in 0..100 {
        if !alive(a) && !alive(b) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("still alive after the timeout: program {} child {}", alive(a), alive(b));
}

// ---- M2 and S7: the trust walk resolves links first and checks who owns each file ----

use std::os::unix::fs::PermissionsExt;

use super::install::{check_build, Trust};
use super::unpack::read_tree;
use crate::local_models::router_binary::{Binary, Owner};

fn mode(p: &Path, m: u32) {
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap(); // not a program
}

/// `<tmp>/data -> <tmp>/open/kagent` with a build folder `build` in it; `<tmp>/open` is what the test changes the mode of.
fn linked_build() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let (open, real) = (tmp.path().join("open"), tmp.path().join("open/kagent"));
    std::fs::create_dir_all(real.join("build")).unwrap();
    mode(tmp.path(), 0o700);
    mode(&real, 0o700);
    mode(&real.join("build"), 0o755);
    kagent_core::testkit::write_program(real.join("build/llama-server"), "#!/bin/sh\n");
    std::os::unix::fs::symlink(&real, tmp.path().join("data")).unwrap();
    (tmp, open, tmp_path_build(&real))
}

fn tmp_path_build(real: &Path) -> PathBuf {
    real.join("build")
}

#[test]
fn a_linked_data_folder_is_walked_through_its_real_parents() {
    // The sticky bit does not excuse a folder others can write: section 13.1 refuses a sticky /tmp too (its test pins that).
    let (tmp, open, _) = linked_build();
    let owner = Owner::of_this_process();
    let trust = Trust { owner: &owner, stop: Some(tmp.path()) };
    let through_link = tmp.path().join("data/build");
    for (m, found) in [(0o777, false), (0o1777, false), (0o755, true)] {
        mode(&open, m);
        match (check_build(&through_link, &trust), found) {
            (Binary::Found(p), true) => assert!(p.starts_with(std::fs::canonicalize(tmp.path()).unwrap().join("open/kagent")), "{p:?}: the real path is run"),
            (Binary::Refused { why, .. }, false) => assert!(why.contains(&open.display().to_string()) && why.contains("written by other users"), "{why}"),
            (other, _) => panic!("mode {m:o}: {other:?}"),
        }
    }
}

#[test]
fn a_file_or_folder_of_another_user_refuses_the_build() {
    let (tmp, _, build) = linked_build();
    let me = kagent_core::sandbox::grants::uid();
    assert!(read_tree(&build, me).is_ok());
    // A test cannot chown without root: the owner it expects is another user's, so everything it finds belongs to "another user".
    let e = read_tree(&build, me + 1).unwrap_err();
    assert!(e.contains("belongs to another user"), "{e}");
    drop(tmp);
}
