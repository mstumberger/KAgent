//! Install and prove (section 13F.7) and the lookup (13F.2) with a fake build: archives made by the system `tar` in a temporary folder
//! from the shape observed on this machine on 2026-12-23 (not documented), a fake `llama-server` written by `testkit::write_program`,
//! served by a fake release host on loopback through the real downloader and its done hook. No network, no real llama-server.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use sha2::{Digest, Sha256};

use super::install::{self, read_installed, Layout, Staged, Trust};
use super::release::{self, Asset, Part};
use super::{Backend, Phase, GROUP};
use crate::local_models::hub::fake::FakeHub;
use crate::local_models::hub::Hub;
use crate::local_models::router_binary::{Binary, Owner};
use crate::local_models::tests::{rig, Rig};

pub(super) const TAG: &str = "b20001";
const SECRET: &str = "sk-abc123def456ghi789jkl012mno";

/// A fake `llama-server`: `--version` names `build`, `--list-devices` prints `devices`; it writes `marker` whenever it runs.
pub(super) fn script(marker: &Path, build: u32, devices: &str) -> String {
    format!("#!/bin/sh\n: > '{}'\ncase \"$1\" in\n--version) echo 'version: {build} (0c93da0d7)' >&2; echo 'built with GNU 13.3.0 for Linux x86_64' >&2;;\n--list-devices) printf '%s' '{devices}';;\nesac\n", marker.display())
}

pub(super) const CUDA_OK: &str = "Available devices:\n  CUDA0: NVIDIA GeForce RTX 3060 (11909 MiB, 11673 MiB free)\n";

pub(super) fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// The two archives of a CUDA 12.8 build of `tag` with `program` as its llama-server, and `extra` run on the main folder first.
pub(super) fn archives(work: &Path, tag: &str, program: &str, extra: impl Fn(&Path)) -> Vec<(String, Vec<u8>)> {
    let src = work.join(format!("src-{tag}"));
    let top = src.join(format!("llama-{tag}"));
    std::fs::create_dir_all(&top).unwrap();
    kagent_core::testkit::write_program(top.join("llama-server"), program);
    std::fs::write(top.join("LICENSE"), "MIT License\n").unwrap();
    std::fs::write(top.join("libggml.so.1.3.0"), b"\x7fELF").unwrap();
    std::os::unix::fs::symlink("libggml.so.1.3.0", top.join("libggml.so.1")).unwrap();
    std::os::unix::fs::symlink("libggml.so.1", top.join("libggml.so")).unwrap();
    extra(&top);
    let rt_top = release::top_folder(tag, Backend::Cuda128, Part::Cudart).unwrap();
    std::fs::create_dir_all(src.join(&rt_top)).unwrap();
    for f in ["libcudart.so.12", "libcublas.so.12", "libcublasLt.so.12"] {
        std::fs::write(src.join(&rt_top).join(f), b"\x7fELF").unwrap();
    }
    [(Part::Main, format!("llama-{tag}")), (Part::Cudart, rt_top)]
        .into_iter()
        .map(|(part, folder)| {
            let name = release::asset_name(tag, Backend::Cuda128, part).unwrap();
            let out = work.join(&name);
            assert!(std::process::Command::new("tar").current_dir(&src).arg("-czf").arg(&out).arg(folder).status().unwrap().success());
            (name, std::fs::read(out).unwrap())
        })
        .collect()
}

pub(super) fn assets(files: &[(String, Vec<u8>)]) -> Vec<Asset> {
    files.iter().map(|(n, b)| Asset { name: n.clone(), size: b.len() as u64, sha256: sha(b), url: String::new() }).collect()
}

/// A folder only its owner can enter (the trust walk of 13.1 then needs no private group).
fn private(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap(); // not a program
}

/// The archives put into `staging/` as finished downloads would be.
pub(super) fn stage(layout: &Layout, files: &[(String, Vec<u8>)]) {
    layout.ensure().unwrap();
    for (n, b) in files {
        std::fs::write(layout.staging().join(n), b).unwrap();
    }
}

pub(super) struct Here {
    pub(super) _dir: tempfile::TempDir,
    pub(super) layout: Layout,
    pub(super) owner: Owner,
    pub(super) marker: PathBuf,
}

pub(super) fn here() -> Here {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    private(&data);
    Here { layout: Layout::new(&data), owner: Owner::of_this_process(), marker: dir.path().join("ran"), _dir: dir }
}

impl Here {
    pub(super) fn trust(&self) -> Trust<'_> {
        Trust { owner: &self.owner, stop: Some(self._dir.path()) }
    }

    async fn install(&self, tag: &str, files: &[(String, Vec<u8>)], sums: Vec<Asset>) -> Result<install::Build, install::Failed> {
        stage(&self.layout, files);
        install::install(&self.layout, &Staged { tag: tag.into(), backend: Backend::Cuda128, assets: sums }, &self.trust()).await
    }

    pub(super) fn left(&self) -> Vec<String> {
        let names = |d: PathBuf| std::fs::read_dir(d).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>()).unwrap_or_default();
        let mut all = names(self.layout.staging());
        all.extend(names(self.layout.builds()));
        all
    }
}

#[tokio::test]
async fn a_build_is_installed_proven_and_recorded() {
    let h = here();
    let files = archives(h._dir.path(), TAG, &script(&h.marker, 20001, CUDA_OK), |_| {});
    let b = h.install(TAG, &files, assets(&files)).await.unwrap();
    assert_eq!((b.tag.as_str(), b.backend, b.sha256s.len()), (TAG, Backend::Cuda128, 2));
    let dir = h.layout.build_dir(TAG, Backend::Cuda128).unwrap();
    assert!(dir.join("llama-server").is_file() && dir.join("libcublasLt.so.12").is_file(), "the runtime is in the same folder");
    assert_eq!(std::fs::read_link(dir.join("libggml.so")).unwrap(), Path::new("libggml.so.1"));
    assert_eq!(h.left(), vec!["b20001-cuda-12.8".to_string()], "the archives and the unpacking folder are gone");
    let rec = read_installed(&h.layout).unwrap().unwrap();
    assert_eq!((rec.active.tag.as_str(), rec.previous), (TAG, None));
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(h.layout.installed_file()).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(&h.layout.root).unwrap().permissions().mode() & 0o777, 0o700);
    assert!(h.marker.exists(), "it ran to prove itself");
    assert!(matches!(install::check_build(&dir, &h.trust()), Binary::Found(_)));
}

#[tokio::test]
async fn a_wrong_sum_deletes_the_archive_and_nothing_is_run() {
    let h = here();
    let files = archives(h._dir.path(), TAG, &script(&h.marker, 20001, CUDA_OK), |_| {});
    let mut sums = assets(&files);
    sums[1].sha256 = sha(b"something else");
    let e = h.install(TAG, &files, sums).await.unwrap_err();
    assert!(e.why.contains("did not match its published SHA-256 and was deleted") && !e.archives_kept, "{e:?}");
    assert!(h.left().is_empty(), "{:?}", h.left());
    assert!(!h.marker.exists(), "a build with a wrong sum never runs");
    assert!(read_installed(&h.layout).unwrap().is_none());
}

#[tokio::test]
async fn a_refused_archive_or_an_untrusted_build_is_never_run() {
    let h = here();
    let files = archives(h._dir.path(), TAG, &script(&h.marker, 20001, CUDA_OK), |top| std::os::unix::fs::symlink("../../x", top.join("evil.so")).unwrap());
    let e = h.install(TAG, &files, assets(&files)).await.unwrap_err();
    assert!(e.why.contains("a link outside its folder"), "{e:?}");
    assert!(h.left().is_empty() && !h.marker.exists());
    // A build owned by someone else (the trust walk of 13.1): refused before it runs.
    let h = here();
    let files = archives(h._dir.path(), TAG, &script(&h.marker, 20001, CUDA_OK), |_| {});
    stage(&h.layout, &files);
    let stranger = Owner { uid: h.owner.uid + 4242, private_gid: None };
    let e = install::install(&h.layout, &Staged { tag: TAG.into(), backend: Backend::Cuda128, assets: assets(&files) }, &Trust { owner: &stranger, stop: Some(h._dir.path()) }).await.unwrap_err();
    assert!(e.why.contains("belongs to another user"), "{e:?}");
    assert!(!h.marker.exists(), "an untrusted build never runs");
    assert!(h.left().is_empty());
}

#[tokio::test]
async fn a_wrong_build_number_and_the_cuda_failure_refuse_and_keep_the_archives() {
    let h = here();
    let files = archives(h._dir.path(), TAG, &script(&h.marker, 99999, CUDA_OK), |_| {});
    let e = h.install(TAG, &files, assets(&files)).await.unwrap_err();
    assert!(e.why.starts_with("this llama-server says it is not build 20001") && e.archives_kept, "{e:?}");
    let mut left = h.left();
    left.sort();
    let mut want: Vec<String> = files.iter().map(|(n, _)| n.clone()).collect();
    want.sort();
    assert_eq!(left, want, "only the verified archives stay");
    assert!(read_installed(&h.layout).unwrap().is_none());

    let h = here();
    let failed = format!("ggml_cuda_init: failed to initialize CUDA: unknown error {SECRET}\nAvailable devices:\n  (none)\n");
    let files = archives(h._dir.path(), TAG, &script(&h.marker, 20001, &failed), |_| {});
    let e = h.install(TAG, &files, assets(&files)).await.unwrap_err();
    assert_eq!(e.why, super::prove::CUDA_REBOOT);
    // Another failure shows the program's last line, scrubbed.
    let h = here();
    let files = archives(h._dir.path(), TAG, &script(&h.marker, 20001, &format!("no device here, key {SECRET}\n")), |_| {});
    let e = h.install(TAG, &files, assets(&files)).await.unwrap_err();
    assert!(e.why.contains("found no CUDA device") && !e.why.contains(SECRET), "{e:?}");
}

#[tokio::test]
async fn a_new_build_keeps_one_previous_and_removes_the_one_before() {
    let h = here();
    for (n, tag) in [(20001, "b20001"), (20002, "b20002"), (20003, "b20003")] {
        let files = archives(h._dir.path(), tag, &script(&h.marker, n, CUDA_OK), |_| {});
        h.install(tag, &files, assets(&files)).await.unwrap();
    }
    let rec = read_installed(&h.layout).unwrap().unwrap();
    assert_eq!((rec.active.tag.as_str(), rec.previous.map(|p| p.tag)), ("b20003", Some("b20002".to_string())));
    let mut left = h.left();
    left.sort();
    assert_eq!(left, ["b20002-cuda-12.8", "b20003-cuda-12.8"]);
}

#[test]
fn a_damaged_or_hostile_record_is_not_read() {
    let h = here();
    h.layout.ensure().unwrap();
    let write = |v: &str| std::fs::write(h.layout.installed_file(), v).unwrap();
    for bad in ["not json", r#"{"active": {"tag": "../x", "backend": "cpu", "sha256s": [], "installedAt": "x"}, "previous": null}"#, r#"{"active": {"tag": "b1", "backend": "rocm", "sha256s": [], "installedAt": "x"}, "previous": null}"#, r#"{"active": {"tag": "b1", "backend": "cpu", "sha256s": [], "installedAt": "x", "folder": "/usr/bin"}, "previous": null}"#] {
        write(bad);
        assert!(read_installed(&h.layout).is_err(), "{bad}");
    }
    write(&json!({"active": {"tag": "b1", "backend": "cuda-12.8", "sha256s": [], "installedAt": "x"}, "previous": null}).to_string());
    assert_eq!(read_installed(&h.layout).unwrap().unwrap().active.backend, Backend::Cuda128);
}

/// The rig of the daemon with the setup's client on a fake host, the trust walk stopping at its temporary folder.
pub(super) async fn daemon(hub: &FakeHub) -> Rig {
    let mut r = rig(None, 8000).await;
    {
        let m = Arc::get_mut(&mut r.lm).unwrap();
        m.llama_files = Hub::llama_for_test(hub.base());
        // The other GitHub client is closed: the group `llama` must never use it.
        m.external = Hub::for_test("http://127.0.0.1:1".into(), r._dir.path().join("none.secret"));
        m.router_cfg.trust_root = Some(r._dir.path().to_path_buf());
        m.router_cfg.search_path = false;
    }
    let data = r.lm.dirs.data.clone();
    std::fs::create_dir_all(&data).unwrap();
    private(&data);
    r.lm.connect_setup();
    r
}

async fn settled(r: &Rig) -> Phase {
    for _ in 0..800 {
        let p = r.lm.setup.phase.lock().unwrap().clone();
        if !matches!(p, Phase::Installing) && read_installed(&r.lm.llama_layout()).ok().flatten().is_some() || matches!(p, Phase::Failed(_)) {
            return p;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the setup did not end");
}

#[tokio::test]
async fn downloads_of_the_group_llama_come_from_the_setup_host_and_are_installed_and_found_first() {
    let hub = FakeHub::start().await;
    let r = daemon(&hub).await;
    let marker = r._dir.path().join("ran");
    let files = archives(r._dir.path(), TAG, &script(&marker, 20001, CUDA_OK), |_| {});
    let mut listed = Vec::new();
    for (name, bytes) in &files {
        hub.file(&format!("/ggml-org/llama.cpp/releases/download/{TAG}/{name}"), bytes.clone());
        listed.push(json!({"name": name, "size": bytes.len(), "digest": format!("sha256:{}", sha(bytes)), "browser_download_url": "https://evil.example/x"}));
    }
    hub.json(&format!("/repos/ggml-org/llama.cpp/releases/tags/{TAG}"), 200, json!({"tag_name": TAG, "draft": false, "assets": listed}));
    assert!(matches!(r.lm.llama_lookup(), Binary::Missing), "nothing yet");
    // What part two's apply does: one download per archive into `staging/`, with the published sum.
    let layout = r.lm.llama_layout();
    layout.ensure().unwrap();
    // Part two's apply records the approved plan before it starts the downloads: the hook installs nothing else.
    *r.lm.setup.plan.lock().unwrap() = Some(super::Plan { tag: TAG.into(), backend: Backend::Cuda128, sha256s: files.iter().map(|(_, b)| sha(b)).collect() });
    for (name, bytes) in &files {
        let url = release::download_url(&hub.base(), TAG, name);
        r.lm.start_url_download(GROUP, name, &url, layout.staging().join(name), bytes.len() as u64, &sha(bytes)).await.unwrap();
    }
    assert_eq!(settled(&r).await, Phase::Idle);
    match r.lm.llama_lookup() {
        Binary::Found(p) => assert_eq!(p, layout.build_dir(TAG, Backend::Cuda128).unwrap().join("llama-server")),
        other => panic!("{other:?}"),
    }
    let info = r.lm.llama_info().await;
    assert_eq!((info["source"].as_str(), info["setup"]["phase"].as_str(), info["setup"]["build"]["tag"].as_str()), (Some("kagent"), Some("idle"), Some(TAG)));
    // The release was read again for this tag (it is not pinned).
    assert!(hub.seen().iter().any(|s| s.path.contains("/releases/tags/b20001")));
    // KAgent's build comes before a test's PATH search: the lookup does not ask PATH while its own build is there.
    assert!(matches!(super::lookup_order(r.lm.own_build(), || panic!("PATH is not asked")), Binary::Found(_)));
}

#[tokio::test]
async fn a_build_folder_others_can_write_is_refused_at_the_lookup() {
    let hub = FakeHub::start().await;
    let r = daemon(&hub).await;
    let marker = r._dir.path().join("ran");
    let files = archives(r._dir.path(), TAG, &script(&marker, 20001, CUDA_OK), |_| {});
    let layout = r.lm.llama_layout();
    stage(&layout, &files);
    let owner = Owner::of_this_process();
    install::install(&layout, &Staged { tag: TAG.into(), backend: Backend::Cuda128, assets: assets(&files) }, &Trust { owner: &owner, stop: Some(r._dir.path()) }).await.unwrap();
    assert!(matches!(r.lm.llama_lookup(), Binary::Found(_)));
    let dir = layout.build_dir(TAG, Backend::Cuda128).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o757)).unwrap(); // not a program
    match r.lm.llama_lookup() {
        Binary::Refused { why, .. } => assert!(why.contains("can be written by other users") && why.contains("KAgent's llama.cpp build"), "{why}"),
        other => panic!("{other:?}"),
    }
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    // A link added to the build after it was placed.
    std::os::unix::fs::symlink("/etc/passwd", dir.join("evil")).unwrap();
    assert!(matches!(r.lm.llama_lookup(), Binary::Refused { .. }));
    std::fs::remove_file(dir.join("evil")).unwrap();
    // A damaged record: no build, the lookup goes on (PATH is off in this test).
    std::fs::write(layout.installed_file(), "{").unwrap();
    assert!(matches!(r.lm.llama_lookup(), Binary::Missing));
    assert!(r.lm.llama_info().await["setup"]["error"].as_str().unwrap().contains("damaged"));
}
