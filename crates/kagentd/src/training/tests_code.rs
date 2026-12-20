//! The owner's code as a source (training.md section 18.3, security work): temporary git repositories made through the one hardened way,
//! every kind of file that must be left out, each with its count, the folders that are refused, and no excerpt with a secret. A fake key is
//! built at run time and only ever asserted with `is_some()` or `is_none()`, never printed.

use std::path::Path;

use super::code_source::{check_folder, cut, name_denied, scan, LeftOut};

fn git(dir: &Path, sub: &str, args: &[&str]) {
    let out = kagent_core::gitsafe::command(dir, sub, args).unwrap().env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(out.status.success(), "git {sub} failed: {}", String::from_utf8_lossy(&out.stderr));
}

fn write(dir: &Path, rel: &str, bytes: &[u8]) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

/// A key-like value no test text spells out.
fn fake_key() -> String {
    format!("sk-{}", "q7w8e9r0".repeat(3))
}

/// A repository with two usable files and one of each kind that is left out.
fn fixture() -> (tempfile::TempDir, tempfile::TempDir) {
    let repo = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let d = repo.path();
    git(d, "init", &["-q"]);
    write(d, "src/lib.rs", b"pub mod util;\n\npub fn area(w: u32, h: u32) -> u32 {\n    w * h\n}\n");
    write(d, "src/util.rs", b"/// Clamp a value.\npub fn clamp(v: i32) -> i32 {\n    v.clamp(0, 9)\n}\n");
    write(d, "README.md", b"not rust\n");
    write(d, ".env", b"A=1\n");
    write(d, "id_rsa", b"key\n");
    write(d, "x.pem", b"key\n");
    write(d, "src/token_store.rs", b"pub fn t() {}\n");
    write(d, "src/ignored.rs", b"pub fn i() {}\n");
    write(d, "src/big.rs", format!("// {}\n", "x".repeat(5000)).as_bytes());
    write(d, "src/bin.rs", b"pub fn b() {}\0\n");
    write(d, "src/keys.rs", format!("pub const K: &str = \"{}\";\n", fake_key()).as_bytes());
    write(d, "src/gone.rs", b"pub fn g() {}\n");
    write(outside.path(), "target.rs", b"pub fn far() {}\n");
    std::os::unix::fs::symlink(outside.path().join("target.rs"), d.join("src/out.rs")).unwrap();
    let names = ["src/lib.rs", "src/util.rs", "README.md", ".env", "id_rsa", "x.pem", "src/token_store.rs", "src/ignored.rs", "src/big.rs", "src/bin.rs", "src/keys.rs", "src/gone.rs", "src/out.rs"];
    let mut args = vec!["-f", "--"];
    args.extend(names);
    git(d, "add", &args);
    write(d, ".gitignore", b"src/ignored.rs\n");
    write(d, "src/untracked.rs", b"pub fn u() {}\n");
    std::fs::remove_file(d.join("src/gone.rs")).unwrap();
    (repo, outside)
}

#[test]
fn every_file_that_must_stay_out_is_left_out_and_counted_exactly() {
    let (repo, _outside) = fixture();
    let s = scan(repo.path().to_str().unwrap(), 4, 7).unwrap();
    assert_eq!(s.folder, std::fs::canonicalize(repo.path()).unwrap());
    assert_eq!(s.files, vec!["src/lib.rs".to_string(), "src/util.rs".to_string()], "only the two clean files, the untracked one never seen");
    assert_eq!(s.tracked, 8, "the tracked .rs files after the names: lib, util, ignored, big, bin, keys, gone, out");
    assert_eq!(s.left_out, LeftOut { name: 4, ignored: 1, link: 1, unreadable: 1, size: 1, binary: 1, secret: 1 });
    assert_eq!(s.excerpts.len(), 2);
    for e in &s.excerpts {
        assert!(kagent_core::secrets::find_secret(&e.text).is_none(), "an excerpt holds a secret");
        assert!(!e.text.contains("q7w8e9r0"));
        assert_eq!(e.folder, s.folder.display().to_string());
    }
    let again = scan(repo.path().to_str().unwrap(), 4, 7).unwrap();
    assert_eq!(again.excerpts, s.excerpts, "the same seed gives the same excerpts in the same order");
    // A larger size limit takes the big file in.
    assert_eq!(scan(repo.path().to_str().unwrap(), 64, 7).unwrap().left_out.size, 0);
}

#[test]
fn a_folder_with_nothing_usable_is_refused_with_its_counts() {
    let repo = tempfile::tempdir().unwrap();
    let d = repo.path();
    git(d, "init", &["-q"]);
    write(d, ".env", b"A=1\n");
    write(d, "src/secret.rs", b"pub fn s() {}\n");
    git(d, "add", &["-f", "--", ".env", "src/secret.rs"]);
    let folder = d.to_str().unwrap();
    assert_eq!(scan(folder, 64, 1).unwrap_err(), format!("no file of {folder} can be used: 0 tracked .rs files, all left out (name 2)"));
    write(d, "src/keys.rs", format!("pub const K: &str = \"{}\";\n", fake_key()).as_bytes());
    git(d, "add", &["--", "src/keys.rs"]);
    let err = scan(folder, 64, 1).unwrap_err();
    assert_eq!(err, format!("no file of {folder} can be used: 1 tracked .rs files, all left out (name 2, secret 1)"));
    assert!(kagent_core::secrets::find_secret(&err).is_none(), "the refusal names no secret");
}

#[test]
fn a_folder_that_is_missing_protected_or_not_the_top_of_a_repository_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("nope");
    let m = missing.to_str().unwrap();
    assert_eq!(check_folder(m).unwrap_err(), format!("the folder {m} does not exist or is not a folder"));
    write(tmp.path(), "file.rs", b"x");
    let f = tmp.path().join("file.rs");
    assert_eq!(check_folder(f.to_str().unwrap()).unwrap_err(), format!("the folder {} does not exist or is not a folder", f.display()));
    let protected = |p: &str| format!("the folder {p} is a protected place (KAgent's own data, credentials, keys): it is never a source");
    assert_eq!(check_folder("/root").unwrap_err(), protected("/root"));
    let home = std::env::var("HOME").unwrap();
    assert_eq!(check_folder(&home).unwrap_err(), protected(&home), "a folder that holds ~/.ssh is refused");
    assert_eq!(check_folder("/").unwrap_err(), protected("/"));
    let link = tmp.path().join("looks-fine");
    std::os::unix::fs::symlink("/root", &link).unwrap();
    assert_eq!(check_folder(link.to_str().unwrap()).unwrap_err(), protected(link.to_str().unwrap()), "the canonical path decides too");
    let not_top = |p: &str| format!("the folder {p} is not the top of a git repository: only files git tracks are read");
    let plain = tmp.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    assert_eq!(check_folder(plain.to_str().unwrap()).unwrap_err(), not_top(plain.to_str().unwrap()));
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, "init", &["-q"]);
    let sub = repo.join("src");
    assert_eq!(check_folder(sub.to_str().unwrap()).unwrap_err(), not_top(sub.to_str().unwrap()), "a folder inside a repository is not its top");
    assert!(check_folder(repo.to_str().unwrap()).is_ok());
    let fake = tmp.path().join("fake");
    std::fs::create_dir_all(&fake).unwrap();
    std::os::unix::fs::symlink(repo.join(".git"), fake.join(".git")).unwrap();
    assert_eq!(check_folder(fake.to_str().unwrap()).unwrap_err(), not_top(fake.to_str().unwrap()), "a .git that is a link is refused");
    assert_eq!(scan(plain.to_str().unwrap(), 64, 1).unwrap_err(), not_top(plain.to_str().unwrap()), "the scan runs the same checks");
}

#[test]
fn names_of_keys_and_credentials_are_denied_and_plain_names_pass() {
    for bad in [".env", ".env.local", "a/.env.rs", "id_rsa", "deploy/id_ed25519.pub", "id_ecdsa", "x.pem", "tls.key", "a.p12", "a.pfx", "a.jks", "a.keystore", "a.gpg", "db.kdbx", "main.tfstate", "src/secrets.rs", "src/Credentials.rs", "src/token.rs", "home/.ssh/config.rs", ".gnupg/x.rs", "conf/.aws/creds.rs", "src/new\nline.rs"] {
        assert!(name_denied(bad), "{bad:?}");
    }
    for good in ["src/lib.rs", "src/main.rs", "crates/app/src/parse.rs", "src/keyboard.rs", "src/environment.rs"] {
        assert!(!name_denied(good), "{good}");
    }
}

#[test]
fn an_excerpt_is_cut_at_a_line_boundary() {
    let text: String = (0..1000).map(|i| format!("let line_{i} = {i};\n")).collect();
    let c = cut(&text, 6_000);
    assert!(c.chars().count() <= 6_000 && c.ends_with('\n') && text.starts_with(&c));
    assert_eq!(cut("short\n", 6_000), "short\n");
    assert_eq!(cut(&"y".repeat(10), 4), "yyyy", "a first line longer than the limit is cut where it reaches it");
}
