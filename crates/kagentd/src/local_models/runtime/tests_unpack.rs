//! The guarded unpack (section 13F.6) on archives made by the system `tar` in a temporary folder. The good archive has the shape
//! observed on this machine on 2026-12-23, not documented (`ls -la` of the owner's unpacked b13435 CUDA build): one level under
//! `llama-b13435/`, plain files and the library link chains `libggml.so -> libggml.so.1 -> libggml.so.1.3.0`. Each refusal has its own
//! archive and leaves no folder behind.

use std::path::{Path, PathBuf};

use super::*;

fn uid() -> u32 {
    kagent_core::sandbox::grants::uid()
}

/// The archives opened as the install opens them, with plenty of room (`room` has its own test).
async fn unpack(archives: &[(PathBuf, String)], dest: &Path) -> Result<(), String> {
    let opened: Vec<_> = archives.iter().map(|(p, t)| (super::Archive::open(p).unwrap(), t.clone())).collect();
    super::unpack(&opened, dest, Some(1 << 30)).await
}

const TOP: &str = "llama-b13435";
const CUDART_TOP: &str = "cudart-llama-b13435-bin-ubuntu-cuda-12.8-x64";

/// A source folder `<work>/src/<TOP>` with the observed shape (small stand-ins for the files).
fn observed(work: &Path) -> PathBuf {
    let top = work.join("src").join(TOP);
    std::fs::create_dir_all(&top).unwrap();
    std::fs::write(top.join("LICENSE"), "MIT License\n").unwrap();
    kagent_core::testkit::write_program(top.join("llama-server"), "#!/bin/sh\necho stand-in\n");
    kagent_core::testkit::write_program(top.join("llama-cli"), "#!/bin/sh\n");
    for (real, mid, short) in [("libggml.so.1.3.0", "libggml.so.1", "libggml.so"), ("libllama.so.1.2.0", "libllama.so.1", "libllama.so")] {
        std::fs::write(top.join(real), b"\x7fELF stand-in").unwrap();
        std::os::unix::fs::symlink(real, top.join(mid)).unwrap();
        std::os::unix::fs::symlink(mid, top.join(short)).unwrap();
    }
    std::fs::write(top.join("libggml-cuda.so"), b"\x7fELF stand-in").unwrap();
    top
}

/// `tar -czf <work>/<name> <args>` run in `<work>/src`.
fn pack(work: &Path, name: &str, args: &[&str]) -> PathBuf {
    let out = work.join(name);
    let status = std::process::Command::new("tar").current_dir(work.join("src")).arg("-czf").arg(&out).args(args).status().unwrap();
    assert!(status.success(), "tar {args:?}");
    out
}

fn one(archive: PathBuf) -> Vec<(PathBuf, String)> {
    vec![(archive, TOP.to_string())]
}

#[tokio::test]
async fn the_observed_shape_with_its_link_chains_is_unpacked_and_checked() {
    let work = tempfile::tempdir().unwrap();
    observed(work.path());
    let main = pack(work.path(), "main.tgz", &[TOP]);
    // The runtime archive: 3 plain files (by the workflow, facts 3).
    let rt = work.path().join("src").join(CUDART_TOP);
    std::fs::create_dir_all(&rt).unwrap();
    for f in ["libcudart.so.12", "libcublas.so.12", "libcublasLt.so.12"] {
        std::fs::write(rt.join(f), b"\x7fELF").unwrap();
    }
    let cudart = pack(work.path(), "cudart.tgz", &[CUDART_TOP]);
    let dest = work.path().join("out.unpacking");
    unpack(&[(main, TOP.into()), (cudart, CUDART_TOP.into())], &dest).await.unwrap();
    let tree = read_tree(&dest, uid()).unwrap();
    assert_eq!(tree.get("libggml.so"), Some(&Kind::Link("libggml.so.1".into())));
    assert_eq!(tree.get("libggml.so.1"), Some(&Kind::Link("libggml.so.1.3.0".into())));
    assert!(matches!(tree.get("libcublasLt.so.12"), Some(Kind::File(4))));
    assert_eq!(tree.len(), 13);
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    assert_eq!(std::fs::metadata(dest.join("llama-server")).unwrap().mode() & 0o777, 0o755);
    assert_eq!(std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777, 0o700, "the unpacking folder is private");
    // The program still runs where it was unpacked (the stand-in).
    assert_eq!(std::process::Command::new(dest.join("llama-server")).output().unwrap().stdout, b"stand-in\n");
}

/// The archive is refused with `why`, and nothing is left where it would have gone.
async fn refused(archives: Vec<(PathBuf, String)>, work: &Path, why: &str) {
    let dest = work.join("out.unpacking");
    let e = unpack(&archives, &dest).await.unwrap_err();
    assert!(e.contains(why) && e.contains("refused"), "want {why:?}, got {e}");
    assert!(std::fs::symlink_metadata(&dest).is_err(), "{why}: nothing is left");
}

#[tokio::test]
async fn each_bad_link_is_refused() {
    for (target, why) in [("../x", "a link outside its folder"), ("/etc/passwd", "a link to an absolute path"), ("not-here.so", "a link to a name it does not hold"), ("sub/libggml.so.1", "a link outside its folder")] {
        let work = tempfile::tempdir().unwrap();
        let top = observed(work.path());
        std::os::unix::fs::symlink(target, top.join("evil.so")).unwrap();
        refused(one(pack(work.path(), "a.tgz", &[TOP])), work.path(), why).await;
    }
    // A loop and a chain of four links.
    let work = tempfile::tempdir().unwrap();
    let top = observed(work.path());
    std::os::unix::fs::symlink("b.so", top.join("a.so")).unwrap();
    std::os::unix::fs::symlink("a.so", top.join("b.so")).unwrap();
    refused(one(pack(work.path(), "a.tgz", &[TOP])), work.path(), "a chain of links longer than 3 or a loop").await;
    let work = tempfile::tempdir().unwrap();
    let top = observed(work.path());
    for (from, to) in [("l1", "l2"), ("l2", "l3"), ("l3", "l4"), ("l4", "LICENSE")] {
        std::os::unix::fs::symlink(to, top.join(from)).unwrap();
    }
    refused(one(pack(work.path(), "a.tgz", &[TOP])), work.path(), "a chain of links longer than 3").await;
}

#[tokio::test]
async fn three_links_to_a_file_pass() {
    let work = tempfile::tempdir().unwrap();
    let top = observed(work.path());
    for (from, to) in [("l1", "l2"), ("l2", "l3"), ("l3", "LICENSE")] {
        std::os::unix::fs::symlink(to, top.join(from)).unwrap();
    }
    unpack(&one(pack(work.path(), "a.tgz", &[TOP])), &work.path().join("out")).await.unwrap();
}

#[tokio::test]
async fn hard_links_fifos_setuid_and_folders_are_refused() {
    let work = tempfile::tempdir().unwrap();
    let top = observed(work.path());
    std::fs::hard_link(top.join("LICENSE"), top.join("COPY")).unwrap();
    refused(one(pack(work.path(), "a.tgz", &[TOP])), work.path(), "a hard link").await;

    let work = tempfile::tempdir().unwrap();
    let top = observed(work.path());
    assert!(std::process::Command::new("mkfifo").arg(top.join("pipe")).status().unwrap().success());
    refused(one(pack(work.path(), "a.tgz", &[TOP])), work.path(), "a FIFO").await;

    let work = tempfile::tempdir().unwrap();
    observed(work.path());
    refused(one(pack(work.path(), "a.tgz", &["--mode=u+s", TOP])), work.path(), "a setuid, setgid or sticky entry").await;
    let work = tempfile::tempdir().unwrap();
    observed(work.path());
    refused(one(pack(work.path(), "a.tgz", &["--mode=g+s", TOP])), work.path(), "a setuid, setgid or sticky entry").await;

    let work = tempfile::tempdir().unwrap();
    let top = observed(work.path());
    std::fs::create_dir_all(top.join("sub")).unwrap();
    std::fs::write(top.join("sub/x"), "x").unwrap();
    refused(one(pack(work.path(), "a.tgz", &[TOP])), work.path(), "a folder inside its top folder").await;
}

#[tokio::test]
async fn names_outside_unusual_absolute_dotted_and_twice_are_refused() {
    let work = tempfile::tempdir().unwrap();
    observed(work.path());
    std::fs::create_dir_all(work.path().join("src/other")).unwrap();
    std::fs::write(work.path().join("src/other/x"), "x").unwrap();
    refused(one(pack(work.path(), "a.tgz", &[TOP, "other"])), work.path(), "an entry outside llama-b13435/").await;

    let work = tempfile::tempdir().unwrap();
    let top = observed(work.path());
    std::fs::write(top.join("a;b"), "x").unwrap();
    refused(one(pack(work.path(), "a.tgz", &[TOP])), work.path(), "an unusual name").await;

    let work = tempfile::tempdir().unwrap();
    let top = observed(work.path());
    std::fs::write(top.join("x -> y"), "x").unwrap();
    refused(one(pack(work.path(), "a.tgz", &[TOP])), work.path(), "an unusual name").await;

    let work = tempfile::tempdir().unwrap();
    observed(work.path());
    refused(one(pack(work.path(), "a.tgz", &["--transform", "s,^llama-b13435/LICENSE,llama-b13435/../evil,", TOP])), work.path(), "a path with ..").await;

    let work = tempfile::tempdir().unwrap();
    observed(work.path());
    refused(one(pack(work.path(), "a.tgz", &["--absolute-names", "--transform", "s,^llama-b13435/LICENSE,/tmp/evil,", TOP])), work.path(), "an absolute path").await;

    let work = tempfile::tempdir().unwrap();
    let top = observed(work.path());
    std::fs::write(top.join("README"), "other text").unwrap();
    refused(one(pack(work.path(), "a.tgz", &["--transform", "s,^llama-b13435/README,llama-b13435/LICENSE,", TOP])), work.path(), "the same name twice").await;
}

#[tokio::test]
async fn too_many_entries_and_a_second_archive_that_overwrites_are_refused() {
    let work = tempfile::tempdir().unwrap();
    let top = observed(work.path());
    for n in 0..MAX_ENTRIES {
        std::fs::write(top.join(format!("f{n}")), "").unwrap();
    }
    refused(one(pack(work.path(), "a.tgz", &[TOP])), work.path(), "more than 500 entries").await;

    let work = tempfile::tempdir().unwrap();
    observed(work.path());
    let main = pack(work.path(), "main.tgz", &[TOP]);
    let rt = work.path().join("src").join(CUDART_TOP);
    std::fs::create_dir_all(&rt).unwrap();
    std::fs::write(rt.join("llama-server"), "replaced").unwrap();
    let cudart = pack(work.path(), "cudart.tgz", &[CUDART_TOP]);
    refused(vec![(main, TOP.into()), (cudart, CUDART_TOP.into())], work.path(), "a name the build already holds").await;
}

/// Lines of `tar -tvz` that cannot be made without root or terabytes, written in GNU tar's long format.
#[test]
fn devices_and_sizes_over_the_cap_are_refused_from_the_listing() {
    let good = "drwxr-xr-x runner/runner 0 2026-12-17 19:53 llama-b13435/\n-rwxr-xr-x runner/runner 30872 2026-12-17 19:53 llama-b13435/llama-server\nlrwxrwxrwx runner/runner 0 2026-12-17 19:51 llama-b13435/libggml.so -> llama-server\n";
    let got = check_listing(good, TOP).unwrap();
    assert_eq!(got.len(), 2);
    for (line, why) in [
        ("crw-r--r-- root/root 1,3 2026-12-17 19:53 llama-b13435/null", "a device"),
        ("brw-r--r-- root/root 8,1 2026-12-17 19:53 llama-b13435/sda", "a device"),
        ("srwxr-xr-x a/b 0 2026-12-17 19:53 llama-b13435/sock", "a special file"),
        ("-rw-r--r-- a/b 4294967296 2026-12-17 19:53 llama-b13435/huge", "more than 3 GiB"),
        ("-rwsr-xr-x a/b 1 2026-12-17 19:53 llama-b13435/suid", "setuid"),
        ("-rwxr-xr-t a/b 1 2026-12-17 19:53 llama-b13435/sticky", "sticky"),
    ] {
        let e = check_listing(&format!("{good}{line}\n"), TOP).unwrap_err();
        assert!(e.contains(why), "{line}: {e}");
    }
    assert!(check_listing("drwxr-xr-x a/b 0 2026-12-17 19:53 llama-b13435/\n", TOP).unwrap_err().contains("no file"));
}

#[tokio::test]
async fn a_tree_that_differs_from_its_listing_is_caught_by_the_walk() {
    let work = tempfile::tempdir().unwrap();
    observed(work.path());
    let archive = pack(work.path(), "a.tgz", &[TOP]);
    let listing = std::process::Command::new("tar").arg("-tvzf").arg(&archive).output().unwrap().stdout;
    let expected = check_listing(&String::from_utf8_lossy(&listing), TOP).unwrap();
    let fresh = || {
        let (a, dest) = (archive.clone(), work.path().join("out"));
        async move {
            unpack(&one(a), &dest).await.unwrap();
            dest
        }
    };
    // A link that leaves the folder, added after the listing.
    let dest = fresh().await;
    std::os::unix::fs::symlink("/etc/passwd", dest.join("evil")).unwrap();
    assert!(check_unpacked(&dest, &expected, uid()).unwrap_err().contains("leaves its folder"));
    // A file the listing did not show.
    let dest = fresh().await;
    std::fs::write(dest.join("extra"), "x").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        // Whatever the umask is, so the listing rule is what refuses it (a group-writable file is refused before).
        std::fs::set_permissions(dest.join("extra"), std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    assert!(check_unpacked(&dest, &expected, uid()).unwrap_err().contains("not what the archive listed"));
    // A link that points elsewhere than listed.
    let dest = fresh().await;
    std::fs::remove_file(dest.join("libggml.so")).unwrap();
    std::os::unix::fs::symlink("libllama.so.1.2.0", dest.join("libggml.so")).unwrap();
    assert!(check_unpacked(&dest, &expected, uid()).unwrap_err().contains("not what the archive listed"));
    // A folder, a setuid file, a file others can write.
    let dest = fresh().await;
    std::fs::create_dir(dest.join("sub")).unwrap();
    assert!(read_tree(&dest, uid()).unwrap_err().contains("a folder or a special file"));
    let dest = fresh().await;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dest.join("LICENSE"), std::fs::Permissions::from_mode(0o4644)).unwrap();
    assert!(read_tree(&dest, uid()).unwrap_err().contains("setuid"));
    std::fs::set_permissions(dest.join("LICENSE"), std::fs::Permissions::from_mode(0o646)).unwrap();
    assert!(read_tree(&dest, uid()).unwrap_err().contains("other users can write"));
    // A missing file.
    let dest = fresh().await;
    std::fs::remove_file(dest.join("LICENSE")).unwrap();
    assert!(check_unpacked(&dest, &expected, uid()).unwrap_err().contains("was not unpacked"));
}

#[tokio::test]
async fn an_old_folder_or_a_link_where_the_unpacking_goes_is_removed_and_never_followed() {
    let work = tempfile::tempdir().unwrap();
    observed(work.path());
    let archive = pack(work.path(), "a.tgz", &[TOP]);
    let elsewhere = work.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("keep"), "x").unwrap();
    let dest = work.path().join("out");
    std::os::unix::fs::symlink(&elsewhere, &dest).unwrap();
    unpack(&one(archive), &dest).await.unwrap();
    assert!(std::fs::symlink_metadata(&dest).unwrap().is_dir(), "a real folder now");
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 1, "the link's target is untouched");
}
