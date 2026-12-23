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
