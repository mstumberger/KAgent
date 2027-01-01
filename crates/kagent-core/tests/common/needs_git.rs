//! For tests that need a newer git than a supported machine may have (Ubuntu 22.04 has 2.34): such a test cannot run there, which is neither a
//! pass nor a failure. It ends at once, says so, and writes its name into the file `KAGENT_TESTS_NOT_RUN` names, where the gate counts it
//! (factory.md section 11.2.5). The unit tests of `workflow` and `tests/workflow` take it in by path.

use std::io::Write;
use std::process::Command;

/// `git version 2.34.1` -> (2, 34).
pub fn parse(version: &str) -> Option<(u32, u32)> {
    let mut n = version.trim().strip_prefix("git version ")?.split(['.', ' ']);
    Some((n.next()?.parse().ok()?, n.next()?.parse().ok()?))
}

/// True when this machine's git is older than `major.minor`: the test returns. A version that cannot be read counts as new enough, so the test
/// runs and shows what is wrong.
pub fn older_than(major: u32, minor: u32) -> bool {
    let out = Command::new("git").arg("--version").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let Some(have) = parse(&out).filter(|v| *v < (major, minor)) else { return false };
    let why = format!("git {major}.{minor} or newer (this is {}.{})", have.0, have.1);
    let name = std::thread::current().name().unwrap_or("a test").to_string();
    eprintln!("NOT RUN: {name} needs {why}");
    if let Some(path) = std::env::var_os("KAGENT_TESTS_NOT_RUN") {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).expect("the list of tests that did not run");
        f.write_all(format!("{why}\t{name}\n").as_bytes()).expect("the list of tests that did not run");
    }
    true
}
