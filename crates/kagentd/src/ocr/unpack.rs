//! Unpacking the helper's tarball (ocr.md section 10.3): the system `tar` lists the entries first; one with an absolute path, a `..`,
//! a link or a place outside the folder the tarball is made of refuses the whole file and nothing is unpacked.

use std::path::Path;
use std::time::Duration;

use super::run::Program;

/// The first `n` whitespace-separated fields skipped: what is left of the line.
fn after_fields(line: &str, n: usize) -> &str {
    let mut rest = line.trim_start();
    for _ in 0..n {
        match rest.find(char::is_whitespace) {
            Some(i) => rest = rest[i..].trim_start(),
            None => return "",
        }
    }
    rest
}

/// The listing of `tar -tvz`: every entry a plain file or folder, named under `top/`, never absolute and never with `..`.
pub fn check_listing(listing: &str, top: &str) -> Result<usize, String> {
    let mut n = 0;
    for line in listing.lines().filter(|l| !l.trim().is_empty()) {
        let kind = line.chars().next().unwrap_or('?');
        let name = after_fields(line, 5);
        if !matches!(kind, '-' | 'd') {
            return Err(format!("the archive holds a link or a special file ({}): it is refused", name.chars().take(80).collect::<String>()));
        }
        if name.is_empty() || name.starts_with('/') || name.split('/').any(|p| p == "..") || name.contains('\0') {
            return Err(format!("the archive has an entry with an unsafe path ({}): it is refused", name.chars().take(80).collect::<String>()));
        }
        if name.trim_end_matches('/') != top && !name.starts_with(&format!("{top}/")) {
            return Err(format!("the archive has an entry outside {top}/ ({}): it is refused", name.chars().take(80).collect::<String>()));
        }
        n += 1;
    }
    if n == 0 {
        return Err("the archive is empty".into());
    }
    Ok(n)
}

/// Unpack `tarball` into `dest` without its top folder `top`, after `check_listing`.
pub async fn extract(tarball: &Path, dest: &Path, top: &str) -> Result<(), String> {
    let tar = kagent_core::tools::xdg::which("tar").ok_or("the program `tar` is not installed: it is needed to unpack the OCR helper")?;
    let listing = Program::new(&tar).args(["-tvzf"]).arg(tarball).run_with(Duration::from_secs(60), 1024 * 1024).await.map_err(|e| format!("the archive could not be listed: {e}"))?;
    check_listing(&String::from_utf8_lossy(&listing), top)?;
    std::fs::create_dir_all(dest).map_err(|e| format!("{} could not be made ({e})", dest.display()))?;
    Program::new(&tar)
        .args(["-xzf"])
        .arg(tarball)
        .arg("-C")
        .arg(dest)
        .args(["--strip-components=1", "--no-same-owner", "--no-same-permissions"])
        .run_with(Duration::from_secs(120), 1024 * 1024)
        .await
        .map_err(|e| format!("the archive could not be unpacked: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::run::tests::script;

    const GOOD: &str = "drwxr-xr-x runner/runner     0 2026-11-27 23:04 lit-linux-x64/\n-rwxr-xr-x runner/runner 25381376 2026-11-27 23:04 lit-linux-x64/lit\n-rw-r--r-- runner/runner 8093160 2026-11-27 23:04 lit-linux-x64/libpdfium.so\n";

    #[test]
    fn the_real_listing_passes_and_each_unsafe_entry_is_refused() {
        assert_eq!(check_listing(GOOD, "lit-linux-x64"), Ok(3));
        let with = |entry: &str| format!("{GOOD}{entry}\n");
        for (entry, why) in [
            ("-rw-r--r-- a/b 1 2026-01-01 00:00 /etc/passwd", "unsafe path"),
            ("-rw-r--r-- a/b 1 2026-01-01 00:00 lit-linux-x64/../../x", "unsafe path"),
            ("-rw-r--r-- a/b 1 2026-01-01 00:00 ../x", "unsafe path"),
            ("lrwxrwxrwx a/b 0 2026-01-01 00:00 lit-linux-x64/l -> /etc/shadow", "link"),
            ("hrw-r--r-- a/b 0 2026-01-01 00:00 lit-linux-x64/h link to lit-linux-x64/lit", "link"),
            ("-rw-r--r-- a/b 1 2026-01-01 00:00 other/file", "outside"),
        ] {
            let e = check_listing(&with(entry), "lit-linux-x64").unwrap_err();
            assert!(e.contains(why) && e.contains("refused"), "{entry}: {e}");
        }
        assert!(check_listing("", "lit-linux-x64").is_err());
    }

    fn pack(dir: &Path, name: &str, args: &[&str]) -> std::path::PathBuf {
        let out = dir.join(name);
        let status = std::process::Command::new("tar").current_dir(dir).args(["-czf"]).arg(&out).args(args).status().unwrap();
        assert!(status.success());
        out
    }

    #[tokio::test]
    async fn a_good_tarball_is_unpacked_without_its_top_folder_and_a_bad_one_leaves_nothing() {
        let work = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(work.path().join("src/lit-linux-x64")).unwrap();
        script(&work.path().join("src/lit-linux-x64"), "lit", "echo ok");
        let good = pack(work.path(), "good.tgz", &["-C", "src", "lit-linux-x64"]);
        let dest = work.path().join("dest");
        extract(&good, &dest, "lit-linux-x64").await.unwrap();
        assert!(dest.join("lit").is_file() && !dest.join("lit-linux-x64").exists());

        // An entry with `..` (made with a name transform) and a symlink.
        let bad = pack(work.path(), "bad.tgz", &["-C", "src", "--transform", "s,^lit-linux-x64/lit,lit-linux-x64/../evil,", "lit-linux-x64"]);
        let dest2 = work.path().join("dest2");
        let e = extract(&bad, &dest2, "lit-linux-x64").await.unwrap_err();
        assert!(e.contains("unsafe path"), "{e}");
        assert!(!dest2.exists(), "nothing was unpacked");
        std::os::unix::fs::symlink("/etc/passwd", work.path().join("src/lit-linux-x64/link")).unwrap();
        let linked = pack(work.path(), "link.tgz", &["-C", "src", "lit-linux-x64"]);
        assert!(extract(&linked, &work.path().join("dest3"), "lit-linux-x64").await.unwrap_err().contains("link"));
        assert!(!work.path().join("dest3").exists());
    }
}
