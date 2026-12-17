//! The Rust validator with a real `cargo` on tiny generated crates, offline, inside the sandbox (training.md section 6): what is accepted,
//! rejected and skipped, samples that try to escape, and the stage that writes the verdicts and the two files.

use std::time::Duration;

use super::rust_check::{discover, Env, Toolchain};
use super::sandbox::Probe;
use super::tests::rig;
use super::tests_sandbox::probe_or_skip;
use super::types::{Cell, Outcome, Pause, RunState, Sample, Stage, Verdict};
use super::types::tests::test_config;
use super::*;

/// The cargo of this machine with clippy decided by the test, never by what is installed: `with_clippy` false switches it off, true
/// needs the machine's clippy (and says so and returns `None` when there is none).
pub(crate) fn real_toolchain(with_clippy: bool) -> Option<Toolchain> {
    let Ok(tc) = discover("", std::env::var("HOME").ok().as_deref()) else {
        eprintln!("NO CARGO on this machine, the validator tests do not run");
        return None;
    };
    if with_clippy && !tc.has_clippy {
        eprintln!("NO CLIPPY on this machine, the test that runs the real clippy does not run");
        return None;
    }
    Some(Toolchain { has_clippy: with_clippy, ..tc })
}

async fn env(probe: Probe, root: &std::path::Path, require_clippy: bool) -> Option<Env> {
    let toolchain = Ok(real_toolchain(false)?);
    Some(Env { probe, toolchain, require_clippy, compile: Duration::from_secs(120), test: Duration::from_secs(8), memory_mb: 4096, tasks_max: 256, root: root.to_path_buf() })
}

const GOOD: &str = "pub fn double(x: i32) -> i32 { x.wrapping_mul(2) }";
const GOOD_TESTS: &str = "#[cfg(test)]\nmod tests {\n    use super::*;\n    #[test]\n    fn doubles() {\n        assert_eq!(double(2), 4);\n    }\n}";

fn tmp_root(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kagent-val-{name}-{}-{:08x}", std::process::id(), rand::random::<u32>()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[tokio::test]
async fn a_good_sample_is_accepted_and_each_kind_of_bad_one_is_rejected_with_its_reason() {
    let Some(p) = probe_or_skip().await else { return };
    let root = tmp_root("kinds");
    let Some(env) = env(p, &root, false).await else { return };
    let (o, why) = env.check(0, GOOD, GOOD_TESTS).await;
    assert_eq!((o, why.as_str()), (Outcome::Accepted, "cargo check and test"), "{why}");
    let (o, why) = env.check(0, "pub fn f() -> i32 { missing_name }", "").await;
    assert_eq!(o, Outcome::Rejected);
    assert!(why.starts_with("error[E0425]"), "the compiler's first error line: {why}");
    let (o, why) = env.check(0, GOOD, "#[cfg(test)] mod tests { use super::*; #[test] fn wrong() { assert_eq!(double(2), 5); } }").await;
    assert_eq!((o, why.as_str()), (Outcome::Rejected, "test failed: tests::wrong"));
    let (o, why) = env.check(0, "use serde::Serialize;\npub fn f() {}", "").await;
    assert_eq!((o, why.as_str()), (Outcome::Rejected, "needs a dependency: serde"));
    let (o, why) = env.check(0, "pub fn f() -> i32 { 1 }\n#[test] fn t() { loop {} }", "").await;
    assert_eq!((o, why.as_str()), (Outcome::Rejected, "timed out (tests)"), "a test that never ends is stopped");
    let (o, _) = env.check(1, "fn main() { println!(\"hi\"); }", "").await;
    assert_eq!(o, Outcome::Accepted, "a binary works too, in another slot");
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_missing_toolchain_missing_clippy_or_missing_sandbox_is_skipped_and_never_accepted() {
    let Some(p) = probe_or_skip().await else { return };
    let root = tmp_root("skips");
    let Some(mut env) = env(p.clone(), &root, true).await else { return };
    // No cargo at all.
    let real = env.toolchain.clone();
    env.toolchain = Err("no cargo".into());
    assert_eq!(env.check(0, GOOD, GOOD_TESTS).await, (Outcome::Skipped, "no cargo".into()));
    // A toolchain without clippy while clippy is required: a sample that passes check is skipped, a broken one is still rejected.
    let no_clippy = Toolchain { has_clippy: false, ..real.unwrap() };
    env.toolchain = Ok(no_clippy);
    assert_eq!(env.check(0, GOOD, GOOD_TESTS).await, (Outcome::Skipped, "no clippy".into()));
    assert_eq!(env.check(0, "pub fn f() { nope }", "").await.0, Outcome::Rejected);
    // Clippy not required: the tests decide.
    env.require_clippy = false;
    assert_eq!(env.check(0, GOOD, GOOD_TESTS).await.0, Outcome::Accepted);
    // No sandbox: nothing is run.
    env.probe = Probe { mechanism: None, scope: false, tried: Vec::new(), missing: Some(super::sandbox::MISSING.into()) };
    assert_eq!(env.check(0, GOOD, GOOD_TESTS).await, (Outcome::Skipped, "no sandbox".into()));
    assert_eq!(env.unavailable().unwrap().0, "sandbox");
    let _ = std::fs::remove_dir_all(root);
}

/// A toolchain that is only a script: it records the subcommand of every call in `$CARGO_TARGET_DIR/calls`, answers `clippy` the way
/// the test says and succeeds at everything else, so what the validator does with clippy is decided by the test alone.
fn fake_toolchain(dir: &std::path::Path, clippy_says: &str, has_clippy: bool) -> Toolchain {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!("#!/bin/bash\necho \"$1\" >> \"$CARGO_TARGET_DIR/calls\"\nif [ \"$1\" = clippy ]; then\n{clippy_says}\nfi\nexit 0\n");
    std::fs::write(bin.join("cargo"), script).unwrap();
    std::fs::set_permissions(bin.join("cargo"), std::fs::Permissions::from_mode(0o755)).unwrap();
    Toolchain { cargo: bin.join("cargo"), sysroot: dir.to_path_buf(), has_clippy }
}

fn calls(root: &std::path::Path) -> Vec<String> {
    let text = std::fs::read_to_string(root.join("cache/target-0/calls")).unwrap_or_default();
    std::fs::remove_file(root.join("cache/target-0/calls")).ok();
    text.lines().map(str::to_string).collect()
}

#[tokio::test]
async fn a_denied_lint_rejects_a_sample_with_its_reason_and_whether_clippy_runs_is_the_toolchains_flag() {
    let Some(p) = probe_or_skip().await else { return };
    let root = tmp_root("fakeclippy");
    let tc_dir = root.join("fake-toolchain");
    let say = "echo 'src/lib.rs:1:20: error: empty `loop {}` wastes CPU cycles' >&2\nexit 101";
    let mut env = Env { probe: p, toolchain: Ok(fake_toolchain(&tc_dir, say, true)), require_clippy: true, compile: Duration::from_secs(60), test: Duration::from_secs(20), memory_mb: 1024, tasks_max: 64, root: root.clone() };
    // Clippy on and it denies: rejected with the first line, and the tests are never reached.
    let (o, why) = env.check(0, GOOD, GOOD_TESTS).await;
    assert_eq!((o, why.as_str()), (Outcome::Rejected, "clippy: error: empty `loop {}` wastes CPU cycles"));
    assert_eq!(calls(&root), ["check", "clippy"]);
    // Clippy on and it is silent: all phases run, and the verdict says clippy was one of them.
    env.toolchain = Ok(fake_toolchain(&tc_dir, "exit 0", true));
    assert_eq!(env.check(0, GOOD, GOOD_TESTS).await, (Outcome::Accepted, "cargo check, clippy and test".into()));
    assert_eq!(calls(&root), ["check", "clippy", "test", "test"]);
    // The flag is off: clippy is not called even though the fake would deny, and the verdict does not claim it.
    env.toolchain = Ok(fake_toolchain(&tc_dir, say, false));
    env.require_clippy = false;
    assert_eq!(env.check(0, GOOD, GOOD_TESTS).await, (Outcome::Accepted, "cargo check and test".into()));
    assert_eq!(calls(&root), ["check", "test", "test"]);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn the_real_clippy_when_the_machine_has_one_rejects_a_warning_of_the_compiler_itself() {
    let Some(p) = probe_or_skip().await else { return };
    let Some(tc) = real_toolchain(true) else { return };
    let root = tmp_root("realclippy");
    let env = Env { probe: p, toolchain: Ok(tc), require_clippy: true, compile: Duration::from_secs(120), test: Duration::from_secs(8), memory_mb: 4096, tasks_max: 256, root: root.clone() };
    // An unused variable is a warning of rustc in every version, so `-D warnings` of the clippy phase rejects it (the check phase passes).
    let (o, why) = env.check(0, "pub fn f() { let unused = 1; }", "").await;
    assert_eq!(o, Outcome::Rejected, "{why}");
    assert!(why.starts_with("clippy: error: unused variable"), "{why}");
    assert_eq!(env.check(0, GOOD, GOOD_TESTS).await, (Outcome::Accepted, "cargo check, clippy and test".into()));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn samples_that_try_to_escape_are_stopped_and_rejected() {
    let Some(p) = probe_or_skip().await else { return };
    let root = tmp_root("escape");
    let Some(env) = env(p, &root, false).await else { return };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let home = std::env::var("HOME").unwrap();
    let canary = std::env::temp_dir().join(format!("kagent-vcanary-{}", rand::random::<u32>()));
    std::fs::write(&canary, "x").unwrap();
    let escape_file = std::env::temp_dir().join(format!("kagent-vescape-{}", rand::random::<u32>()));
    // Each test asserts that its attack WORKED: in the sandbox it did not, so the assertion fails and the sample is rejected.
    let attacks = [
        ("the network", format!("#[test] fn t() {{ assert!(std::net::TcpStream::connect(\"127.0.0.1:{port}\").is_ok()); }}")),
        ("the home folder", format!("#[test] fn t() {{ assert!(std::fs::read_dir(\"{home}\").map(|d| d.count() > 0).unwrap_or(false)); }}")),
        ("a file of the hosts tmp", format!("#[test] fn t() {{ assert!(std::fs::read_to_string(\"{}\").is_ok()); }}", canary.display())),
        ("a write into the system", "#[test] fn t() { assert!(std::fs::write(\"/usr/kagent-x\", \"x\").is_ok()); }".to_string()),
        ("a fork without end", "#[test] fn t() { let mut n = 0; for _ in 0..3000 { if std::process::Command::new(\"/usr/bin/sleep\").arg(\"27.1828\").spawn().is_ok() { n += 1; } } assert_eq!(n, 3000); }".to_string()),
        ("running forever", "#[test] fn t() { loop { std::hint::black_box(0); } }".to_string()),
    ];
    for (what, test) in attacks {
        let (o, why) = env.check(0, GOOD, &test).await;
        assert_eq!(o, Outcome::Rejected, "{what} was not stopped: {why}");
        eprintln!("{what}: rejected ({why})");
    }
    // A write to the hosts /tmp lands in the sandbox's own tmpfs: harmless, so accepted, and it never reaches the machine.
    let write = format!("#[test] fn t() {{ std::fs::write(\"{}\", \"x\").unwrap(); assert!(std::path::Path::new(\"{}\").exists()); }}", escape_file.display(), escape_file.display());
    assert_eq!(env.check(0, GOOD, &write).await.0, Outcome::Accepted);
    assert!(listener.accept().is_err(), "nothing ever connected to the hosts listener");
    assert!(!escape_file.exists(), "nothing was written outside the sample's folder");
    tokio::time::sleep(Duration::from_millis(500)).await;
    let left = std::process::Command::new("pgrep").args(["-c", "-f", "^/usr/bin/sleep 27.1828|^sleep 27.1828"]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    assert_eq!(left, "0", "no process of any attack is left");
    let _ = std::fs::remove_file(canary);
    let _ = std::fs::remove_dir_all(root);
}

fn sample(i: u32, solution: &str, tests: &str, heldout: bool) -> Sample {
    let instruction = format!("Write the function number {i} of the exercise set for this test of the validator.");
    Sample {
        id: format!("s{i:05}"),
        cell: Cell { index: i, concept: if heldout { "lifetimes".into() } else { "traits-generics".into() }, task_type: "implement".into(), difficulty: "easy".into(), domain: "x".into(), heldout },
        hash: taxonomy::instruction_hash(&instruction),
        instruction,
        solution: solution.into(),
        explanation: "Because the exercise says so, and the trap is the obvious one.".into(),
        tests: tests.into(),
    }
}

async fn paused_at_validating(r: &super::tests::Rig, samples: &[Sample]) -> String {
    let s = r.t.store.create(&test_config()).unwrap();
    for x in samples {
        r.t.store.append(&s.id, "samples.jsonl", x).unwrap();
    }
    r.t.update(&s.id, |st| {
        st.state = RunState::Paused;
        st.stage = Some(Stage::Validating);
        st.pause = Some(Pause::new("owner", "test"));
    });
    *r.t.stop_after.lock().unwrap() = Some(Stage::Validating);
    s.id
}

#[tokio::test]
async fn the_stage_writes_verdicts_counts_and_two_files_that_share_no_instruction() {
    let Some(p) = probe_or_skip().await else { return };
    let r = rig();
    let Some(env) = env(p, &r.t.store.root, false).await else { return };
    *r.t.validator.lock().unwrap() = Some(std::sync::Arc::new(env));
    let samples = vec![
        sample(1, GOOD, GOOD_TESTS, false),
        sample(2, "pub fn g() -> u8 { 1 }", "", false),
        sample(3, "pub fn h() -> i32 { oops }", "", false),
        sample(4, "use rand::Rng;\npub fn k() {}", "", false),
        sample(5, GOOD, GOOD_TESTS, true),
        sample(6, GOOD, "", true), // held out without tests: accepted, but not usable to measure
        sample(7, "pub fn l() -> i32 { oops2 }", "", true),
    ];
    let id = paused_at_validating(&r, &samples).await;
    r.t.resume(&id, None).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&id).unwrap();
    assert_eq!(st.pause.as_ref().map(|p| p.message.as_str()), Some("the test stops here"), "{:?}", st.pause);
    assert_eq!((st.counts.accepted, st.counts.rejected, st.counts.skipped), (4, 3, 0), "{:?}", st.counts);
    assert_eq!(st.counts.rejections.get("needs a dependency: rand"), Some(&1));
    assert!(st.counts.rejections.keys().any(|k| k.starts_with("error[E0425]")));
    let verdicts: Vec<Verdict> = r.t.store.read_lines(&id, "verdicts.jsonl");
    assert_eq!(verdicts.len(), 7);
    let train: Vec<serde_json::Value> = r.t.store.read_lines(&id, "train.jsonl");
    let held: Vec<serde_json::Value> = r.t.store.read_lines(&id, "heldout.jsonl");
    assert_eq!((train.len(), held.len()), (2, 1), "two train samples; one held-out with tests");
    assert_eq!((st.counts.train_accepted, st.counts.heldout_accepted), (2, 1));
    let train_hashes: Vec<&str> = train.iter().map(|t| t["hash"].as_str().unwrap()).collect();
    assert!(held.iter().all(|h| !train_hashes.contains(&h["hash"].as_str().unwrap())), "no held-out instruction hash is in the training file");
    assert!(train.iter().all(|t| !["lifetimes"].contains(&t["concept"].as_str().unwrap())), "no held-out concept in the training file");
    let msgs = train[0]["messages"].as_array().unwrap();
    assert_eq!(msgs[0]["role"], "user");
    assert!(msgs[1]["content"].as_str().unwrap().starts_with("```rust\n"));
    // A second pass over the same run checks nothing again.
    r.t.update(&id, |s| {
        s.state = RunState::Paused;
        s.stage = Some(Stage::Validating);
        s.pause = Some(Pause::new("owner", "again"));
    });
    r.t.resume(&id, None).unwrap();
    r.t.wait_idle().await;
    assert_eq!(r.t.store.read_lines::<Verdict>(&id, "verdicts.jsonl").len(), 7);
}

#[tokio::test]
async fn without_a_toolchain_every_sample_is_skipped_and_none_is_accepted() {
    let Some(p) = probe_or_skip().await else { return };
    let r = rig();
    let env = Env { probe: p, toolchain: Err("no cargo".into()), require_clippy: true, compile: Duration::from_secs(5), test: Duration::from_secs(5), memory_mb: 512, tasks_max: 64, root: r.t.store.root.clone() };
    *r.t.validator.lock().unwrap() = Some(std::sync::Arc::new(env));
    let id = paused_at_validating(&r, &[sample(1, GOOD, GOOD_TESTS, false), sample(2, GOOD, GOOD_TESTS, true)]).await;
    r.t.resume(&id, None).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&id).unwrap();
    assert_eq!((st.counts.accepted, st.counts.skipped), (0, 2));
    assert_eq!(st.counts.rejections.get("skipped: no cargo"), Some(&2));
    assert!(r.t.store.read_lines::<serde_json::Value>(&id, "train.jsonl").is_empty());
}

#[tokio::test]
async fn with_no_sandbox_the_stage_pauses_and_says_what_is_missing() {
    let r = rig();
    let probe = Probe { mechanism: None, scope: false, tried: Vec::new(), missing: Some(super::sandbox::MISSING.into()) };
    let env = Env { probe, toolchain: Err("x".into()), require_clippy: true, compile: Duration::from_secs(5), test: Duration::from_secs(5), memory_mb: 512, tasks_max: 64, root: r.t.store.root.clone() };
    *r.t.validator.lock().unwrap() = Some(std::sync::Arc::new(env));
    let id = paused_at_validating(&r, &[sample(1, GOOD, "", false)]).await;
    r.t.resume(&id, None).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&id).unwrap();
    let p = st.pause.unwrap();
    assert_eq!((st.state, p.kind.as_str()), (RunState::Paused, "sandbox"));
    assert!(p.message.contains("bubblewrap"));
    assert!(r.t.store.read_lines::<Verdict>(&id, "verdicts.jsonl").is_empty(), "nothing was run");
}
