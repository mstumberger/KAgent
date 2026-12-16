//! Names the commit a build was made from, so that `scripts/install.sh` can see that the programs and the web files belong together
//! (docs/specs/install.md section 3). `KAGENT_COMMIT`: the first 12 characters of HEAD, or `unknown` (no git, no checkout).
//! `KAGENT_TREE`: `clean`, `dirty` (uncommitted change under `crates/`, `Cargo.toml`, `Cargo.lock`) or `unknown`. No dependency: it
//! runs `git`. It runs again when HEAD moves, when the branch it names moves and when a source changes.

use std::path::{Path, PathBuf};
use std::process::Command;

fn git(root: &Path, args: &[&str]) -> Option<String> {
    // Read-only calls, with no hook and no fsmonitor of the checkout run.
    let out = Command::new("git").args(["--no-pager", "--no-optional-locks", "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"]).args(args).current_dir(root).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn watch(root: &Path, path: &str) {
    if let Some(p) = git(root, &["rev-parse", "--git-path", path]) {
        let p = PathBuf::from(p);
        println!("cargo:rerun-if-changed={}", if p.is_absolute() { p } else { root.join(p) }.display());
    }
}

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default()).join("../..");
    let commit = git(&root, &["rev-parse", "--short=12", "HEAD"]).filter(|c| !c.is_empty()).unwrap_or_else(|| "unknown".into());
    let tree = match git(&root, &["status", "--porcelain", "--", "crates", "Cargo.toml", "Cargo.lock"]) {
        Some(s) if s.is_empty() => "clean",
        Some(_) => "dirty",
        None => "unknown",
    };
    println!("cargo:rustc-env=KAGENT_COMMIT={commit}");
    println!("cargo:rustc-env=KAGENT_TREE={tree}");
    watch(&root, "HEAD");
    watch(&root, "packed-refs");
    if let Some(head) = git(&root, &["symbolic-ref", "-q", "HEAD"]) {
        watch(&root, &head);
    }
    for src in ["crates", "Cargo.toml", "Cargo.lock"] {
        println!("cargo:rerun-if-changed={}", root.join(src).display());
    }
}
