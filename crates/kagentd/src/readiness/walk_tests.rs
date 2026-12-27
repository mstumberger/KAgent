//! The source walk of the readiness guard (pr-readiness.md section 10): only the guard names the `gh` program for readiness, no other
//! readiness source starts a process, and the words of the token commands, of the GraphQL call and of the merge mutation appear in no
//! other non-test source of the workspace. The code of no source (comments and the inline test module left out) names `GH_DEBUG` or
//! gives a child a `GH_` variable but the fixed quiet ones. The one other `gh` caller is the time tracker's evidence collector
//! (time-tracker.md, K3): it is a listed exception, pinned to its own two fixed commands through its runner with a cleared environment.

use std::path::{Path, PathBuf};

/// A copy of `kagent_core::gitsafe`'s rule (it is `pub(crate)` there).
fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    rel.contains("/tests/") || name.starts_with("tests") || name.ends_with("tests.rs") || name.ends_with("_test.rs")
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() && !p.ends_with("target") && !p.ends_with("node_modules") {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

const GUARD: &str = "crates/kagentd/src/readiness/gh.rs";
const NAMES_GH: [&str; 6] = [
    // Reads commands and runs none: `gh` is a program whose `--body` is prose (tools.md section 16).
    "crates/kagent-core/src/safety/shape.rs",
    "crates/kagentd/src/tracker/evidence/gh.rs",
    "crates/kagentd/src/tracker/evidence/mod.rs",
    "crates/kagentd/src/tracker/evidence/settings.rs",
    "crates/kagentd/src/tracker/evidence/run.rs",
    GUARD,
];
/// Words no source but the guard may hold: the token commands, the GraphQL call, the merge mutation.
const WORDS: [&str; 6] = ["--show-token", "\"auth\", \"token\"", "\"token\", \"auth\"", "api graphql", "\"graphql\"", "mergePullRequest"];
/// The `GH_` variables code may name for a child: the quiet ones both runners set. `GH_CONFIG_DIR` only in the guard (it passes the owner's
/// own one, checked). Any other (`GH_DEBUG`, `GH_HOST`, `GH_TOKEN`, ...) in code is a finding; in a comment or a test it is not.
const GH_VARS: [&str; 3] = ["GH_PROMPT_DISABLED", "GH_NO_UPDATE_NOTIFIER", "GH_TELEMETRY"];
/// The time tracker's `gh` caller and its runner (the listed exception).
const TRACKER_GH: &str = "crates/kagentd/src/tracker/evidence/gh.rs";
const TRACKER_RUNNER: &str = "crates/kagentd/src/tracker/evidence/sys.rs";
/// The tracker's only `gh` commands (their first two words): the login check and the pull request search of its evidence.
const TRACKER_COMMANDS: [&str; 2] = ["\"auth\", \"status\"", "\"search\", \"prs\""];
/// The tracker's runner clears the daemon's environment before it starts a program.
const TRACKER_CLEARED: &str = "cmd.env_clear().envs(child_env(";

/// The code of a source: full-line comments out, and the inline test module (`#[cfg(test)]` then `mod x {`) out to its closing brace.
fn code_only(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < lines.len() {
        let next = lines.get(i + 1).map(|l| l.trim()).unwrap_or("");
        if lines[i].trim() == "#[cfg(test)]" && next.starts_with("mod ") && next.ends_with('{') {
            let mut depth = 0i64;
            i += 1;
            while i < lines.len() {
                depth += lines[i].matches('{').count() as i64 - lines[i].matches('}').count() as i64;
                i += 1;
                if depth <= 0 {
                    break;
                }
            }
            continue;
        }
        if !lines[i].trim_start().starts_with("//") {
            out.push(lines[i]);
        }
        i += 1;
    }
    out.join("\n")
}

/// The `GH_` names in string literals of `code`.
fn gh_vars(code: &str) -> Vec<String> {
    code.match_indices("\"GH_").filter_map(|(i, _)| code[i + 1..].split('"').next().map(String::from)).collect()
}
/// Ways a readiness source would start a process of its own.
const SPAWNS: [&str; 6] = ["Command::new", "tokio_command", "process::Command", "std::process", "tokio::process", ".spawn()"];

/// What breaks the rules in `files` (relative path, text).
fn findings(files: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (rel, text) in files {
        if is_test_file(rel) {
            continue;
        }
        if text.contains("\"gh\"") && !NAMES_GH.contains(&rel.as_str()) {
            out.push(format!("{rel} names the gh program"));
        }
        if text.contains("run(\"gh\"") && rel != TRACKER_GH {
            out.push(format!("{rel} runs gh"));
        }
        if rel == TRACKER_GH {
            for (i, _) in text.match_indices("run(\"gh\", ") {
                let args = &text[i + "run(\"gh\", ".len()..];
                if !TRACKER_COMMANDS.iter().any(|c| args.starts_with(&format!("&[{c}"))) {
                    out.push(format!("{rel} runs gh with a command that is not the tracker's own: {}", args.chars().take(40).collect::<String>()));
                }
            }
        }
        if rel == TRACKER_RUNNER && !text.contains(TRACKER_CLEARED) {
            out.push(format!("{rel} no longer clears the environment of the programs it runs"));
        }
        let code = code_only(text);
        if code.contains("GH_DEBUG") {
            out.push(format!("{rel} holds GH_DEBUG"));
        }
        for v in gh_vars(&code) {
            if !GH_VARS.contains(&v.as_str()) && !(rel == GUARD && v == "GH_CONFIG_DIR") {
                out.push(format!("{rel} names {v} for a child"));
            }
        }
        for w in WORDS {
            if text.contains(w) && !(rel == GUARD && w == "\"graphql\"") {
                out.push(format!("{rel} holds {w}"));
            }
        }
        if rel.starts_with("crates/kagentd/src/readiness/") && rel != GUARD {
            for s in SPAWNS {
                if text.contains(s) {
                    out.push(format!("{rel} starts a process ({s})"));
                }
            }
        }
    }
    out
}

#[test]
fn no_other_source_runs_gh_with_its_own_arguments() {
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    let mut paths = Vec::new();
    walk(&root.join("crates"), &mut paths);
    assert!(paths.len() > 200, "the walk found the sources");
    let files: Vec<(String, String)> =
        paths.iter().map(|p| (p.strip_prefix(&root).unwrap().to_string_lossy().to_string(), std::fs::read_to_string(p).unwrap_or_default())).collect();
    let named: Vec<&str> = files.iter().filter(|(r, t)| !is_test_file(r) && t.contains("\"gh\"")).map(|(r, _)| r.as_str()).collect();
    let mut named = named;
    named.sort();
    let mut want = NAMES_GH.to_vec();
    want.sort();
    assert_eq!(named, want, "the files that name the gh program");
    let bad = findings(&files);
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn the_walk_finds_a_planted_call() {
    let f = |rel: &str, text: &str| vec![(rel.to_string(), text.to_string())];
    assert!(!findings(&f("crates/kagentd/src/runs/x.rs", "let p = \"gh\";")).is_empty(), "another file naming gh");
    assert!(!findings(&f("crates/kagentd/src/tracker/evidence/run.rs", "sys.run(\"gh\", &[\"pr\"])")).is_empty(), "another runner of gh");
    assert!(!findings(&f("crates/kagent-core/src/x.rs", "[\"auth\", \"token\"]")).is_empty(), "the token command");
    assert!(!findings(&f("crates/kagentd/src/x.rs", "env(\"GH_DEBUG\", \"api\")")).is_empty(), "the debug log");
    assert!(!findings(&f("crates/kagentd/src/x.rs", "const D: &str = \"GH_DEBUG\";")).is_empty(), "the debug log as a constant");
    assert!(!findings(&f("crates/kagentd/src/x.rs", "cmd.env(\"GH_HOST\", \"evil\")")).is_empty(), "another host for a child");
    assert!(!findings(&f("crates/kagentd/src/x.rs", "envs([(\"GH_TOKEN\", t)])")).is_empty(), "a token for a child");
    assert!(!findings(&f("crates/kagentd/src/x.rs", "env(\"GH_CONFIG_DIR\", d)")).is_empty(), "the config folder outside the guard");
    let dropped = "/// drops `GH_DEBUG` and `GH_TOKEN`\nfn a() {}\n#[cfg(test)]\nmod tests {\n    const BAD: [&str; 2] = [\"GH_DEBUG\", \"GH_HOST\"];\n}\n";
    assert!(findings(&f("crates/kagentd/src/x.rs", dropped)).is_empty(), "a comment or the test module that names what is dropped");
    let after = format!("{dropped}fn b() {{ cmd.env(\"GH_DEBUG\", \"api\"); }}\n");
    assert!(!findings(&f("crates/kagentd/src/x.rs", &after)).is_empty(), "code after the test module is still read");
    let tracker = |t: &str| findings(&f(TRACKER_GH, t));
    assert!(tracker("ctx.sys.run(\"gh\", &[\"auth\", \"status\"], None); ctx.sys.run(\"gh\", &[\"search\", \"prs\", flag], None)").is_empty(), "the tracker's own two");
    assert!(!tracker("ctx.sys.run(\"gh\", &[\"pr\", \"merge\", \"1\"], None)").is_empty(), "a new tracker command");
    assert!(!tracker("ctx.sys.run(\"gh\", &args, None)").is_empty(), "argv from elsewhere");
    assert!(!findings(&f(TRACKER_RUNNER, "cmd.args(args).envs(child_env(p, None));")).is_empty(), "the tracker's runner without env_clear");
    assert!(!findings(&f("crates/kagentd/src/x.rs", "\"mutation{mergePullRequest}\"")).is_empty(), "the merge mutation");
    assert!(!findings(&f("crates/kagentd/src/x.rs", "[\"api\", \"graphql\"]")).is_empty(), "the GraphQL call");
    assert!(!findings(&f("crates/kagentd/src/readiness/poll.rs", "tokio::process::Command::new(p)")).is_empty(), "a spawn in readiness");
    assert!(findings(&f("crates/kagentd/src/readiness/gh_tests.rs", "\"gh\" GH_DEBUG Command::new")).is_empty(), "test files are not walked");
    assert!(findings(&f(GUARD, "\"gh\" Command::new \"graphql\"")).is_empty(), "the guard itself may");
}
