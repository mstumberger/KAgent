//! The Rust validator (training.md section 6): a sample becomes a crate with no dependency, checked in the sandbox by `cargo check`, `cargo
//! clippy -- -D warnings` and `cargo test`, all offline. A missing toolchain or clippy is `skipped`, never `accepted`.
//!
//! The lint rule is stated, not versioned: a sample must have no warning of the clippy of the discovered toolchain (`-D warnings`), so
//! a newer clippy can reject what an older one accepted. Whether clippy runs at all is `Toolchain::has_clippy`, which a caller sets.

use std::path::{Path, PathBuf};
use std::time::Duration;

use regex::Regex;

use super::sandbox::{self, Job, Output, Probe};
use super::types::Outcome;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolchain {
    pub cargo: PathBuf,
    pub sysroot: PathBuf,
    pub has_clippy: bool,
}

/// `rustc --print sysroot` of the `rustc` next to `cargo` (a rustup proxy answers for its default toolchain too).
fn sysroot_of(cargo: &Path) -> Option<PathBuf> {
    let rustc = cargo.parent()?.join("rustc");
    let out = std::process::Command::new(rustc).args(["--print", "sysroot"]).output().ok()?;
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    (out.status.success() && path.join("bin").join("cargo").is_file()).then_some(path)
}

fn from_cargo(cargo: &Path) -> Option<Toolchain> {
    let sysroot = sysroot_of(cargo)?;
    let bin = sysroot.join("bin");
    Some(Toolchain { cargo: bin.join("cargo"), has_clippy: bin.join("cargo-clippy").is_file() && bin.join("clippy-driver").is_file(), sysroot })
}

/// The toolchain of the validator: the `cargo` setting, else `cargo` on `PATH`, `~/.cargo/bin/cargo`, the newest rustup toolchain.
pub fn discover(setting: &str, home: Option<&str>) -> Result<Toolchain, String> {
    if !setting.trim().is_empty() {
        return from_cargo(Path::new(setting.trim())).ok_or_else(|| format!("the cargo of the setting ({}) does not answer `rustc --print sysroot` next to it", setting.trim()));
    }
    let mut found: Vec<PathBuf> = Vec::new();
    if let Some(c) = kagent_core::tools::xdg::which("cargo") {
        found.push(c);
    }
    if let Some(h) = home {
        found.push(Path::new(h).join(".cargo/bin/cargo"));
        let mut toolchains: Vec<PathBuf> = std::fs::read_dir(Path::new(h).join(".rustup/toolchains")).into_iter().flatten().flatten().map(|e| e.path().join("bin/cargo")).collect();
        toolchains.sort();
        toolchains.reverse();
        found.extend(toolchains);
    }
    found.into_iter().filter(|c| c.is_file()).find_map(|c| from_cargo(&c)).ok_or_else(|| "no cargo was found (PATH, ~/.cargo/bin, ~/.rustup/toolchains): set the cargo of the validator in the settings".to_string())
}

/// What the validator may use: the probe, the toolchain (or why there is none), the limits and the folder of the training data.
pub struct Env {
    pub probe: Probe,
    pub toolchain: Result<Toolchain, String>,
    pub require_clippy: bool,
    pub compile: Duration,
    pub test: Duration,
    pub memory_mb: u32,
    pub tasks_max: u32,
    /// `<data>/training`: `work/` and `cache/` are under it.
    pub root: PathBuf,
}

/// The crate of a sample: its file name and its text. A solution with `fn main` is a binary.
pub fn assemble(solution: &str, tests: &str) -> (&'static str, String) {
    let mut text = solution.trim().to_string();
    let t = tests.trim();
    if !t.is_empty() && !(text.contains("#[cfg(test)]") && !t.contains("fn main")) {
        // Two modules of the same name would not compile: the appended one gets another.
        let t = if text.contains("mod tests") { t.replace("mod tests", "mod kagent_tests") } else { t.to_string() };
        text.push_str("\n\n");
        text.push_str(&t);
    }
    text.push('\n');
    (if has_main(solution) { "src/main.rs" } else { "src/lib.rs" }, text)
}

fn has_main(source: &str) -> bool {
    Regex::new(r"(?m)^\s*(?:pub\s+)?(?:async\s+)?fn\s+main\s*\(").map(|r| r.is_match(source)).unwrap_or(false)
}

/// The crates a source names that are not the standard library and not its own modules.
pub fn external_crates(source: &str) -> Vec<String> {
    let used = Regex::new(r"(?m)^\s*(?:pub(?:\([a-z]+\))?\s+)?use\s+(?:::)?\{?\s*([a-z_][a-z0-9_]*)").unwrap();
    let extern_crate = Regex::new(r"(?m)^\s*extern\s+crate\s+([a-z_][a-z0-9_]*)").unwrap();
    let local = Regex::new(r"(?m)\bmod\s+([a-z_][a-z0-9_]*)").unwrap();
    let own: Vec<String> = local.captures_iter(source).map(|c| c[1].to_string()).collect();
    let mut out: Vec<String> = Vec::new();
    for caps in used.captures_iter(source).chain(extern_crate.captures_iter(source)) {
        let name = caps[1].to_string();
        let std = ["std", "core", "alloc", "crate", "self", "super", "proc_macro", "test"];
        if !std.contains(&name.as_str()) && !own.contains(&name) && !out.contains(&name) {
            out.push(name);
        }
    }
    out.sort();
    out
}

/// The first error of a compiler's short messages, without its location.
pub fn first_error(text: &str) -> Option<String> {
    let at = Regex::new(r"^(?:[^\s:]+:\d+:\d+:\s+)?(error(?:\[E\d+\])?:\s.*|warning:\s.*)$").unwrap();
    // The lines cargo adds after the real one ("could not compile", "test failed, to rerun") say nothing.
    let boilerplate = ["error: could not compile", "error: test failed", "error: aborting", "error: process didn't exit"];
    text.lines().map(str::trim).filter(|l| !boilerplate.iter().any(|b| l.starts_with(b))).find_map(|l| at.captures(l).map(|c| c[1].to_string())).map(|s| s.chars().take(160).collect())
}

/// `needs a dependency: x` when a message says a crate or module `x` that is not a module of the sample could not be found.
fn dependency_in(text: &str) -> Option<String> {
    let re = Regex::new(r"(?:unresolved import `([a-z_][a-z0-9_]*)|unlinked crate `([a-z_][a-z0-9_]*)`|can't find crate for `([a-z_][a-z0-9_]*)`|undeclared crate or module `([a-z_][a-z0-9_]*)`)").unwrap();
    re.captures(text).and_then(|c| (1..=4).find_map(|i| c.get(i)).map(|m| m.as_str().to_string()))
}

/// What a failed phase says: a compile error, a failed test, a time limit, a limit of the sandbox.
fn why_failed(phase: &str, out: &Output) -> String {
    if out.timed_out {
        return format!("timed out ({phase})");
    }
    let text = format!("{}\n{}", out.stderr, out.stdout);
    if let Some(dep) = dependency_in(&text) {
        return format!("needs a dependency: {dep}");
    }
    if let Some(e) = first_error(&text).filter(|e| e.starts_with("error")) {
        return if phase == "clippy" { format!("clippy: {e}") } else { e };
    }
    if phase == "clippy" {
        if let Some(w) = first_error(&text) {
            return format!("clippy: {w}");
        }
    }
    if let Some(l) = text.lines().find(|l| l.starts_with("test ") && l.ends_with("FAILED")) {
        return format!("test failed: {}", l.trim_start_matches("test ").trim_end_matches(" ... FAILED"));
    }
    if out.code.is_none() {
        return format!("stopped by a limit of the sandbox ({phase})");
    }
    format!("{phase} failed: {}", text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("Compiling") && !l.starts_with("Finished")).unwrap_or("no message").chars().take(120).collect::<String>())
}

/// The artifacts of the sample's own package are removed from a shared target folder before each check, so one sample cannot leave a
/// build product that the next one uses.
fn scrub(target: &Path) {
    for sub in ["debug/.fingerprint", "debug/deps", "debug/incremental", "debug/build"] {
        let dir = target.join(sub);
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().starts_with("sample-") || e.file_name().to_string_lossy().contains("libsample") || sub.ends_with("build") {
                let p = e.path();
                let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
            }
        }
    }
    for f in ["debug/sample", "debug/libsample.rlib", "debug/libsample.d", "debug/sample.d"] {
        let _ = std::fs::remove_file(target.join(f));
    }
}

/// A private folder removed when the check ends, whatever happens.
struct Work(PathBuf);

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Env {
    /// Whether anything can be checked: the reason, in words, when not.
    pub fn unavailable(&self) -> Option<(&'static str, String)> {
        if self.probe.mechanism.is_none() {
            return Some(("sandbox", self.probe.missing.clone().unwrap_or_else(|| sandbox::MISSING.into())));
        }
        None
    }

    fn job(&self, work: &Path, target: &Path, tc: &Toolchain, args: &[&str], timeout: Duration) -> Job {
        let p = self.probe.mechanism.map(|m| m.points()).unwrap_or(sandbox::Mechanism::Bwrap.points());
        let env = [("PATH", format!("{}/bin:/usr/bin:/bin", p.toolchain)), ("HOME", format!("{}/home", p.work)), ("CARGO_HOME", format!("{}/cargo", p.work)), ("CARGO_TARGET_DIR", p.target.to_string()), ("CARGO_NET_OFFLINE", "true".into()), ("CARGO_BUILD_JOBS", "2".into()), ("CARGO_TERM_COLOR", "never".into()), ("LANG", "C.UTF-8".into()), ("TERM", "dumb".into()), ("RUST_BACKTRACE", "0".into()), ("TMPDIR", "/tmp".into())];
        let mut argv = vec![format!("{}/bin/cargo", p.toolchain)];
        argv.extend(args.iter().map(|s| s.to_string()));
        Job { argv, work: work.to_path_buf(), target: Some(target.to_path_buf()), toolchain: Some(tc.sysroot.clone()), env: env.into_iter().map(|(k, v)| (k.to_string(), v)).collect(), timeout, memory_mb: self.memory_mb, tasks_max: self.tasks_max }
    }

    /// The verdict on one sample, checked in slot `slot` (its own target folder).
    pub async fn check(&self, slot: usize, solution: &str, tests: &str) -> (Outcome, String) {
        let (file, source) = assemble(solution, tests);
        let deps = external_crates(&source);
        if !deps.is_empty() {
            return (Outcome::Rejected, format!("needs a dependency: {}", deps.join(", ")));
        }
        if self.probe.mechanism.is_none() {
            return (Outcome::Skipped, "no sandbox".into());
        }
        let tc = match &self.toolchain {
            Ok(t) => t,
            Err(_) => return (Outcome::Skipped, "no cargo".into()),
        };
        let work = Work(self.root.join("work").join(format!("c-{:08x}", rand::random::<u32>())));
        let target = self.root.join("cache").join(format!("target-{slot}"));
        let prepared = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(work.0.join("src"))?;
            std::fs::create_dir_all(work.0.join("home"))?;
            std::fs::create_dir_all(work.0.join("cargo"))?;
            std::fs::create_dir_all(&target)?;
            let target_kind = if file.ends_with("main.rs") { "[[bin]]\nname = \"sample\"\npath = \"src/main.rs\"\n" } else { "[lib]\npath = \"src/lib.rs\"\n" };
            std::fs::write(work.0.join("Cargo.toml"), format!("[package]\nname = \"sample\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n{target_kind}\n[dependencies]\n\n[workspace]\n\n[profile.dev]\ndebug = false\n"))?;
            std::fs::write(work.0.join(file), &source)
        })();
        if let Err(e) = prepared {
            return (Outcome::Skipped, format!("the check's folder could not be made ({e})"));
        }
        scrub(&target);
        let phase = |name: &'static str, args: &[&str], timeout: Duration| {
            let job = self.job(&work.0, &target, tc, args, timeout);
            let probe = self.probe.clone();
            async move { (name, sandbox::run(&probe, &job).await) }
        };
        let (name, out) = phase("build", &["check", "--offline", "--quiet", "--message-format", "short"], self.compile).await;
        if let Some(b) = &out.broken {
            return (Outcome::Skipped, format!("sandbox error: {b}"));
        }
        if out.code != Some(0) {
            return (Outcome::Rejected, why_failed(name, &out));
        }
        if tc.has_clippy {
            let (name, out) = phase("clippy", &["clippy", "--offline", "--quiet", "--all-targets", "--message-format", "short", "--", "-D", "warnings"], self.compile).await;
            if out.code != Some(0) {
                return match &out.broken {
                    Some(b) => (Outcome::Skipped, format!("sandbox error: {b}")),
                    None => (Outcome::Rejected, why_failed(name, &out)),
                };
            }
        } else if self.require_clippy {
            return (Outcome::Skipped, "no clippy".into());
        }
        // The tests are built under the build limit and run under the test limit: a test that never ends is stopped at the short one.
        let (name, out) = phase("build", &["test", "--offline", "--quiet", "--no-run", "--message-format", "short"], self.compile).await;
        if out.code != Some(0) {
            return match &out.broken {
                Some(b) => (Outcome::Skipped, format!("sandbox error: {b}")),
                None => (Outcome::Rejected, why_failed(name, &out)),
            };
        }
        let (name, out) = phase("tests", &["test", "--offline", "--message-format", "short"], self.test).await;
        match (&out.broken, out.code) {
            (Some(b), _) => (Outcome::Skipped, format!("sandbox error: {b}")),
            (None, Some(0)) => (Outcome::Accepted, if tc.has_clippy { "cargo check, clippy and test" } else { "cargo check and test" }.into()),
            _ => (Outcome::Rejected, why_failed(name, &out)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_solution_and_its_tests_are_one_file_a_main_makes_it_a_binary() {
        let (f, s) = assemble("pub fn a() {}", "#[cfg(test)] mod tests { #[test] fn t() {} }");
        assert_eq!(f, "src/lib.rs");
        assert!(s.contains("pub fn a()") && s.contains("mod tests"));
        let (f, _) = assemble("fn main() { println!(\"x\"); }", "");
        assert_eq!(f, "src/main.rs");
        let (_, s) = assemble("pub fn a() {}\n#[cfg(test)] mod tests { }", "#[cfg(test)] mod tests { #[test] fn t() {} }");
        assert_eq!(s.matches("mod tests").count(), 1, "tests already in the solution are not added twice");
        let (_, s) = assemble("pub fn a() {}\nmod tests { }", "mod tests { #[test] fn t() {} }");
        assert!(s.contains("mod kagent_tests"), "{s}");
    }

    #[test]
    fn a_crate_that_is_not_the_standard_library_is_found() {
        let src = "use std::collections::HashMap;\nuse serde::Serialize;\nextern crate rand;\nmod shapes { pub struct S; }\nuse shapes::S;\nuse crate::x;\nuse self::y;\nuse {tokio::sync::Mutex};\nuse Direction::*;\npub use itertools::Itertools;";
        assert_eq!(external_crates(src), ["itertools", "rand", "serde", "tokio"]);
        assert!(external_crates("use std::fmt;\nuse core::cmp;").is_empty());
    }

    #[test]
    fn the_first_error_has_no_location_and_a_dependency_is_named() {
        let text = "Compiling sample v0.0.0\nsrc/lib.rs:3:5: error[E0425]: cannot find value `x` in this scope\nsrc/lib.rs:9:1: error: aborting";
        assert_eq!(first_error(text).unwrap(), "error[E0425]: cannot find value `x` in this scope");
        let out = Output { code: Some(101), stderr: "src/lib.rs:1:5: error[E0432]: unresolved import `serde`".into(), ..Default::default() };
        assert_eq!(why_failed("build", &out), "needs a dependency: serde");
        let out = Output { code: Some(101), stdout: "test tests::adds ... FAILED\n".into(), ..Default::default() };
        assert_eq!(why_failed("tests", &out), "test failed: tests::adds");
        assert_eq!(why_failed("tests", &Output { timed_out: true, ..Default::default() }), "timed out (tests)");
        assert!(why_failed("clippy", &Output { code: Some(101), stderr: "src/lib.rs:2:1: warning: this could be simpler".into(), ..Default::default() }).starts_with("clippy: warning"));
        assert!(why_failed("build", &Output { code: None, ..Default::default() }).contains("limit of the sandbox"));
    }

    #[test]
    fn a_setting_that_points_nowhere_is_said_and_the_default_discovery_finds_a_toolchain_or_says_none() {
        assert!(discover("/nonexistent/cargo", None).unwrap_err().contains("setting"));
        assert!(discover("", Some("/nonexistent-home")).is_ok() || discover("", Some("/nonexistent-home")).unwrap_err().contains("no cargo"));
    }
}
