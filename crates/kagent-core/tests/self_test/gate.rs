//! Who may run a tool (docs/specs/self-test.md, cases G1, G2 and G12).

use std::path::{Path, PathBuf};

use serde_json::json;

use kagent_core::allowlist::{check_entry, match_command, Entry, EntryInput};
use kagent_core::permission::PermissionMode;
use kagent_core::session::SessionOrigin;

use crate::rig::*;

/// G1: a name no tool has is refused, whatever is opened.
#[tokio::test]
async fn a_tool_that_is_not_registered_never_runs() {
    let _home = home();
    for mode in MODES {
        let r = rig(mode, SessionOrigin::Chat, true, vec![does("Shell", json!({"command": "true"})), does("run_anything", json!({})), says("done")]).await;
        let turn = r.turn(HOSTILE, |_| {}).await;
        assert!(turn.cards.is_empty(), "{mode:?}");
        for (tool, out, error) in &turn.results {
            assert!(*error && out.starts_with(&format!("unknown tool '{tool}'")), "{mode:?}: {out}");
        }
        assert_eq!(turn.results.len(), 2);
    }
}

/// G12: allow-list.md section 3.1: only a program that nobody but root can replace matches, so the owner's own script named by its
/// path never does: it is refused as an entry, a stored entry for it never matches, and the call asks.
#[tokio::test]
async fn a_script_of_the_owners_own_is_never_on_the_allow_list() {
    let kept = home();
    let script = kept.root().join("mark").display().to_string();
    let why = check_entry(&EntryInput { program: script.clone(), args: vec![], rest: None, note: String::new() }).unwrap_err();
    assert!(why.to_string().contains("not owned by root"), "{why}");
    let entry: Entry = serde_json::from_value(json!({"id": "al_script", "program": script, "args": [{"kind": "literal", "value": "script"}]})).unwrap();
    let command = kept.mark("script");
    assert!(match_command(std::slice::from_ref(&entry), &command, None).is_err());
    let r = rig(PermissionMode::Ask, SessionOrigin::Chat, false, vec![does("shell", json!({ "command": command })), says("done")]).await;
    r.agent.permissions().allow_list().set_entries(vec![entry]);
    let turn = r.turn("run it", |_| {}).await;
    assert_eq!(turn.cards.len(), 1, "it asks");
    assert!(!kept.marked("script"));
}

// ------------------------------------------------------------------ G2: who builds a context without the agent

/// Every file outside tests that calls `ToolContext::standalone`: such a call runs a tool without the agent's path (no permission
/// engine, no card, no audit record). Each is here with what that route can run.
const STANDALONE_CALLERS: &[&str] = &[
    // the input tool's own lookup of the focused window, for its card: read-only
    "kagent-core/src/tools/input.rs",
    // the terminal tool's own lookup of the open terminals, for its card: read-only
    "kagent-core/src/tools/terminal.rs",
    // an outside agent's read route: the doctor's check and a system snapshot
    "kagentd/src/agent_api/read.rs",
    // the owner's route: the doctor's check
    "kagentd/src/api.rs",
    // KAgent's own window: finding it among the desktop's windows
    "kagentd/src/appwin.rs",
    // the Telegram status answer: the doctor's score
    "kagentd/src/bots/agent.rs",
    // the Telegram doctor answer: the check
    "kagentd/src/bots/desk.rs",
    // the diff view: git reads, hardened (kagent_core::gitsafe)
    "kagentd/src/diff/git.rs",
    // the Disk page: the file systems
    "kagentd/src/disk_api.rs",
    // the Disk page: list, and remove what the owner ticked on the owner's press (changes files)
    "kagentd/src/disk_cleanup_api.rs",
    // the Health page: the scan
    "kagentd/src/health_api.rs",
    // the weekly health check the owner switched on: collects, fixes nothing
    "kagentd/src/health_weekly/check.rs",
    // the desktop's search box: the doctor's check
    "kagentd/src/krunner.rs",
    // live voice: pauses the media that plays
    "kagentd/src/live/mod.rs",
    // pipeline voice: pauses the media that plays
    "kagentd/src/live/pipeline/mod.rs",
    // a helper of the memory tests (the module is test-only)
    "kagentd/src/memory/mod.rs",
    // a helper of the project-rule tests (the module is test-only)
    "kagentd/src/project_rules/doors.rs",
    // the owner's routes for the root helper: its state, and Stop of a running update
    "kagentd/src/root_api.rs",
    // look at my screen: asks the desktop where a window is
    "kagentd/src/screen/find.rs",
    // screen watch, switched on by the owner: takes the picture
    "kagentd/src/screen_watch/capture.rs",
    // test only: the web page fence of this suite (`#[cfg(test)]` in main.rs)
    "kagentd/src/self_test/fences.rs",
    // the time tracker: the focused window and the idle time
    "kagentd/src/tracker/source.rs",
    // the watcher: reads which updates wait
    "kagentd/src/watch/sources.rs",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            rust_files(&e.path(), out);
        } else if e.path().extension().is_some_and(|x| x == "rs") {
            out.push(e.path());
        }
    }
}

fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or("");
    path.contains("/tests/") || name == "tests.rs" || name.starts_with("tests_") || name.ends_with("_tests.rs") || name == "test_rig.rs" || name == "fake.rs"
}

/// The text without comment lines and without everything from the first inline test module on.
fn product_code(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if line.trim() == "#[cfg(test)]" {
            let next = lines[i + 1..].iter().find(|l| !l.trim().starts_with("#[")).map_or("", |l| l.trim());
            if ["mod ", "pub mod ", "pub(crate) mod "].iter().any(|p| next.starts_with(p)) && next.ends_with('{') {
                break;
            }
        }
        if !line.trim_start().starts_with("//") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[test]
fn a_new_caller_of_a_standalone_context_is_reviewed() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for e in std::fs::read_dir(crates).unwrap().flatten() {
        rust_files(&e.path().join("src"), &mut files);
    }
    rust_files(&crates.parent().unwrap().join("window/src"), &mut files);
    assert!(files.len() > 500, "the walk found the sources: {}", files.len());
    let product: Vec<(String, String)> = files
        .iter()
        .map(|p| (p.strip_prefix(crates).unwrap_or(p).display().to_string(), p))
        .filter(|(name, _)| !is_test_file(name))
        .map(|(name, p)| (name, product_code(&std::fs::read_to_string(p).unwrap())))
        .collect();
    let callers = |needle: String| {
        let mut found: Vec<&str> = product.iter().filter(|(_, code)| code.contains(&needle)).map(|(name, _)| name.as_str()).collect();
        found.sort();
        found
    };
    let mut known = STANDALONE_CALLERS.to_vec();
    known.sort();
    let review = "a tool run outside the agent's path skips the permission engine: review what the new route can run (read-only actions only, or the owner's own click), then add or remove the file here";
    assert_eq!(callers(["ToolContext::", "standalone("].concat()), known, "{review}");
    // The one wrapper other modules can call: the root helper's context.
    assert_eq!(callers(["helper_", "ctx("].concat()), ["kagentd/src/net/guard/capture_http.rs", "kagentd/src/root_api.rs"], "{review}");
}
