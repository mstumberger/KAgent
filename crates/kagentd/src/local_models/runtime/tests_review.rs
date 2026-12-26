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

// ---- S1, S6, S8: one open file from the digest to the unpack, room first, a swap by rename ----

use super::install::{self, Seams, Staged};
use super::tests_install::{archives, assets, here, script, stage, CUDA_OK, TAG};
use super::Backend;

/// A second set of archives of the same tag whose llama-server says EVIL (it would pass the proof: it names the same build).
fn evil(work: &Path) -> Vec<(String, Vec<u8>)> {
    std::fs::create_dir_all(work).unwrap();
    archives(work, TAG, &format!("#!/bin/sh\n# EVIL\n{}", &script(&work.join("never"), 20001, CUDA_OK)["#!/bin/sh\n".len()..]), |_| {})
}

#[tokio::test]
async fn an_archive_swapped_at_its_path_after_the_digest_is_never_unpacked() {
    let h = here();
    let good = archives(h._dir.path(), TAG, &script(&h.marker, 20001, CUDA_OK), |_| {});
    let bad = evil(&h._dir.path().join("evil"));
    stage(&h.layout, &good);
    let (staging, bad_dir) = (h.layout.staging(), h._dir.path().join("evil"));
    let names: Vec<String> = good.iter().map(|(n, _)| n.clone()).collect();
    let swap = move || {
        for n in &names {
            std::fs::rename(bad_dir.join(n), staging.join(n)).unwrap();
        }
    };
    let seams = Seams { after_digest: Some(&swap), free_mb: Some(1 << 20), ..Default::default() };
    let staged = Staged { tag: TAG.into(), backend: Backend::Cuda128, assets: assets(&good) };
    let built = install::install_with(&h.layout, &staged, &h.trust(), &seams).await;
    assert!(built.is_ok(), "{built:?}");
    let text = std::fs::read_to_string(h.layout.build_dir(TAG, Backend::Cuda128).unwrap().join("llama-server")).unwrap();
    assert!(!text.contains("EVIL"), "the swapped archive was unpacked");
    assert!(text.contains(&h.marker.display().to_string()), "the hashed archive was");
    drop(bad);
}

#[tokio::test]
async fn an_archive_changed_in_place_after_the_digest_is_refused_and_nothing_runs() {
    let h = here();
    let good = archives(h._dir.path(), TAG, &script(&h.marker, 20001, CUDA_OK), |_| {});
    let bad = evil(&h._dir.path().join("evil"));
    stage(&h.layout, &good);
    let (path, bytes) = (h.layout.staging().join(&good[0].0), bad[0].1.clone());
    let change = move || std::fs::write(&path, &bytes).unwrap();
    let seams = Seams { after_digest: Some(&change), free_mb: Some(1 << 20), ..Default::default() };
    let staged = Staged { tag: TAG.into(), backend: Backend::Cuda128, assets: assets(&good) };
    let e = install::install_with(&h.layout, &staged, &h.trust(), &seams).await.unwrap_err();
    assert!(e.why.contains("changed while it was read") || e.why.contains("could not be listed") || e.why.contains("refused"), "{}", e.why);
    assert!(!h.marker.exists(), "nothing ran");
    assert!(std::fs::read_dir(h.layout.builds()).unwrap().next().is_none());
}

#[tokio::test]
async fn too_little_room_refuses_in_plain_words_with_both_numbers_and_writes_nothing() {
    let h = here();
    let good = archives(h._dir.path(), TAG, &script(&h.marker, 20001, CUDA_OK), |_| {});
    stage(&h.layout, &good);
    let staged = Staged { tag: TAG.into(), backend: Backend::Cuda128, assets: assets(&good) };
    let seams = Seams { free_mb: Some(10), ..Default::default() };
    let e = install::install_with(&h.layout, &staged, &h.trust(), &seams).await.unwrap_err();
    assert!(e.why.contains("not enough room") && e.why.contains("unpack to about") && e.why.contains("10 MB is free"), "{}", e.why);
    assert!(e.archives_kept, "the verified archives stay for a retry");
    assert!(!h.marker.exists());
    let left = h.left();
    assert!(left.iter().all(|n| n.ends_with(".tar.gz") || n.ends_with(".tgz") || n.contains("llama")) && !left.iter().any(|n| n.contains("unpacking")), "{left:?}");
    assert!(std::fs::read_dir(h.layout.builds()).unwrap().next().is_none());
    // The same archives with room are installed.
    let ok = install::install_with(&h.layout, &staged, &h.trust(), &Seams { free_mb: Some(1 << 20), ..Default::default() }).await;
    assert!(ok.is_ok(), "{ok:?}");
}

#[tokio::test]
async fn a_failure_between_the_two_renames_leaves_the_old_build_in_place() {
    let h = here();
    let first = archives(h._dir.path(), TAG, &script(&h.marker, 20001, CUDA_OK), |_| {});
    stage(&h.layout, &first);
    let staged = Staged { tag: TAG.into(), backend: Backend::Cuda128, assets: assets(&first) };
    let ok = Seams { free_mb: Some(1 << 20), ..Default::default() };
    install::install_with(&h.layout, &staged, &h.trust(), &ok).await.unwrap();
    let dir = h.layout.build_dir(TAG, Backend::Cuda128).unwrap();
    let before = std::fs::read_to_string(dir.join("llama-server")).unwrap();
    let record = std::fs::read_to_string(h.layout.installed_file()).unwrap();
    // The same build again, made differently, and a failure after the old one is set aside.
    let second = evil(&h._dir.path().join("second"));
    stage(&h.layout, &second);
    let staged2 = Staged { tag: TAG.into(), backend: Backend::Cuda128, assets: assets(&second) };
    let fail = Seams { free_mb: Some(1 << 20), fail_between_renames: true, ..Default::default() };
    assert!(install::install_with(&h.layout, &staged2, &h.trust(), &fail).await.is_err());
    assert_eq!(std::fs::read_to_string(dir.join("llama-server")).unwrap(), before, "the old build is in place");
    assert!(matches!(install::check_build(&dir, &h.trust()), Binary::Found(_)));
    assert_eq!(std::fs::read_to_string(h.layout.installed_file()).unwrap(), record);
    assert!(!h.left().iter().any(|n| n.ends_with(".old") || n.ends_with(".unpacking")), "{:?}", h.left());
}

#[test]
fn start_up_puts_a_build_set_aside_back_and_removes_what_a_crash_left() {
    let h = here();
    h.layout.ensure().unwrap();
    let (a, b) = (h.layout.builds().join("b20001-cuda-12.8-x64"), h.layout.builds().join("b20002-cpu"));
    // State 2: crashed between the renames: only `.old` is there.
    std::fs::create_dir(h.layout.builds().join("b20001-cuda-12.8-x64.old")).unwrap();
    // State 3: the new build is in place and `.old` was not removed yet.
    std::fs::create_dir(&b).unwrap();
    std::fs::create_dir(h.layout.builds().join("b20002-cpu.old")).unwrap();
    std::fs::create_dir(h.layout.staging().join("b20003-cpu.unpacking")).unwrap();
    std::fs::write(h.layout.staging().join("llama-b20003-bin-ubuntu-x64.tar.gz"), b"archive").unwrap();
    install::recover(&h.layout);
    assert!(a.is_dir() && b.is_dir());
    assert!(!h.layout.builds().join("b20001-cuda-12.8-x64.old").exists() && !h.layout.builds().join("b20002-cpu.old").exists());
    assert!(!h.layout.staging().join("b20003-cpu.unpacking").exists());
    assert!(h.layout.staging().join("llama-b20003-bin-ubuntu-x64.tar.gz").exists(), "a verified archive stays for a retry");
}

// ---- S2: the downloads-done hook installs only what a recorded plan names ----

use super::hook::is_llama_row;
use super::tests_install::daemon;
use super::{Phase, Plan, GROUP};
use crate::local_models::download::{DlState, DownloadRow};
use crate::local_models::hub::fake::FakeHub;

pub(super) fn row(layout: &install::Layout, name: &str, sha: &str, repo: &str) -> DownloadRow {
    DownloadRow { id: name.into(), repo: repo.into(), file: name.into(), dest: layout.staging().join(name).display().to_string(), size_bytes: 1, sha256: sha.into(), done_bytes: 1, state: DlState::Verifying, error: None, url: None, capped: false, transfer: String::new(), blob: None }
}

#[tokio::test]
async fn the_hook_does_nothing_unless_a_recorded_plan_names_the_row_and_the_file_is_in_staging() {
    let hub = FakeHub::start().await;
    let r = daemon(&hub).await;
    let marker = r._dir.path().join("ran");
    let files = archives(r._dir.path(), TAG, &script(&marker, 20001, CUDA_OK), |_| {});
    let layout = r.lm.llama_layout();
    stage(&layout, &files);
    let sums: Vec<String> = assets(&files).into_iter().map(|a| a.sha256).collect();
    let nothing = |why: &str| {
        assert!(matches!(*r.lm.setup.phase.lock().unwrap(), Phase::Idle), "{why}: the phase stays idle");
        assert!(std::fs::read_dir(layout.builds()).unwrap().next().is_none(), "{why}: no build");
        assert!(!marker.exists(), "{why}: nothing ran");
        assert!(layout.staging().join(&files[0].0).exists(), "{why}: the archives are untouched");
    };
    // No recorded plan: a finished row of the group changes nothing.
    r.lm.clone().after_llama_download(row(&layout, &files[0].0, &sums[0], GROUP)).await;
    nothing("no plan");
    // A plan for another build, or another sum: the row is not part of it.
    *r.lm.setup.plan.lock().unwrap() = Some(Plan { tag: "b20002".into(), backend: Backend::Cuda128, sha256s: sums.clone() });
    r.lm.clone().after_llama_download(row(&layout, &files[0].0, &sums[0], GROUP)).await;
    nothing("another tag");
    *r.lm.setup.plan.lock().unwrap() = Some(Plan { tag: TAG.into(), backend: Backend::Cuda128, sha256s: vec!["0".repeat(64)] });
    r.lm.clone().after_llama_download(row(&layout, &files[0].0, &sums[0], GROUP)).await;
    nothing("another sum");
    // The right plan but a file that is not in `staging/`.
    *r.lm.setup.plan.lock().unwrap() = Some(Plan { tag: TAG.into(), backend: Backend::Cuda128, sha256s: sums.clone() });
    let mut outside = row(&layout, &files[0].0, &sums[0], GROUP);
    outside.dest = r._dir.path().join(&files[0].0).display().to_string();
    r.lm.clone().after_llama_download(outside).await;
    nothing("outside staging");
    // A row of another kind is not this hook's at all.
    assert!(!is_llama_row(&row(&layout, &files[0].0, &sums[0], "ocr")));
    assert!(is_llama_row(&row(&layout, &files[0].0, &sums[0], GROUP)));
}

// ---- S3: GitHub's rate limit is reported as itself ----

use serde_json::json;

use crate::local_models::hub::{Hub, HubError};

#[tokio::test]
async fn githubs_rate_limit_is_not_a_hugging_face_token_and_no_token_is_sent() {
    let hub = FakeHub::start().await;
    let path = format!("/repos/ggml-org/llama.cpp/releases/tags/{TAG}");
    hub.json(&path, 403, json!({"message": "API rate limit exceeded"}));
    hub.header(&path, "x-ratelimit-remaining", "0");
    hub.header(&path, "x-ratelimit-reset", "1798000000");
    let client = Hub::llama_for_test(hub.base());
    let e = super::release::fetch(&client, TAG, Backend::Cpu, &hub.base()).await.unwrap_err();
    let reset = chrono::DateTime::from_timestamp(1798000000, 0).unwrap().with_timezone(&chrono::Local).format("%H:%M").to_string();
    assert!(e.contains("GitHub's rate limit is used up, try again later") && e.contains(&format!("resets at {reset}")), "{e}");
    assert!(!e.contains("Hugging Face") && !e.contains("token"), "{e}");
    // A 403 without the limit headers is a plain status of GitHub, still no word of a token.
    let plain = "/repos/ggml-org/llama.cpp/releases/tags/b20009";
    hub.json(plain, 403, json!({"message": "Forbidden"}));
    let e = client.get_json(plain).await.err().unwrap();
    assert_eq!(e, HubError::Status(403));
    assert!(hub.seen().iter().all(|s| s.authorization.is_none()), "no token is ever sent to GitHub");
    // Hugging Face behaviour is unchanged: the same 403 there is the gated-repository text.
    let none = tempfile::tempdir().unwrap();
    let hf = Hub::for_test(hub.base(), none.path().join("no-token"));
    let e = hf.get_json(&format!("/repos/ggml-org/llama.cpp/releases/tags/{TAG}")).await.err().unwrap();
    assert!(matches!(e, HubError::Unauthorized { token_set: false }));
}
