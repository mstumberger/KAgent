//! What may start (coders.md section 11, "tool and settings"): the folder rule through the launcher, the probe's refusals, the
//! cap, and the profiles. Part of `tests.rs`.

use std::time::Duration;

use kagent_core::agent::children::{CoderLauncher, CoderTool};
use serde_json::json;

use super::*;

#[tokio::test]
async fn a_project_is_a_name_or_a_folder_the_card_approves_and_never_root_home_or_kagents_own() {
    let r = rig().await;
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap();
    // The roots of the projects are the owner's setting; a folder with a marker is a project.
    let root = r.dir.path().join("code");
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(root.join("app/Cargo.toml"), "").unwrap();
    r.settings.write().unwrap().patch(json!({"desktop": {"projectRoots": [root.display().to_string()]}})).unwrap();
    let app = std::fs::canonicalize(root.join("app")).unwrap();
    assert_eq!(r.coders.resolve_project("app", None).unwrap(), app);
    assert_eq!(r.coders.resolve_project("", Some(&app)).unwrap(), app, "the default is the folder of the conversation when it is a project");
    assert!(r.coders.resolve_project("", Some(&r.project)).unwrap_err().contains("name the project: app"), "a folder that is no project is not taken by default");
    assert!(r.coders.resolve_project("nothing", None).unwrap_err().contains("the projects are app"));
    assert!(!r.coders.outside_projects("app") && !r.coders.outside_projects(&app.display().to_string()));
    // A folder that is not a project: allowed, and the call is then a card of its own (`outside_projects`).
    let elsewhere = r.project.display().to_string();
    assert!(r.coders.outside_projects(&elsewhere));
    assert_eq!(r.coders.resolve_project(&elsewhere, None).unwrap(), r.project);
    // Never these, however they are written.
    assert!(r.coders.resolve_project("/", None).unwrap_err().contains("never works in /"));
    assert!(r.coders.resolve_project(&home.display().to_string(), None).unwrap_err().contains("home folder itself"));
    assert!(r.coders.resolve_project(&r.dir.path().join("config").display().to_string(), None).unwrap_err().contains("KAgent's own"));
    assert!(r.coders.resolve_project(&r.dir.path().join("data").display().to_string(), None).unwrap_err().contains("KAgent's own"));
    assert!(r.coders.resolve_project(&r.dir.path().join("missing").display().to_string(), None).unwrap_err().contains("not a folder"));
}

#[tokio::test]
async fn a_tool_that_is_not_installed_or_not_supported_starts_nothing_and_the_cap_counts_starts() {
    let r = rig().await;
    let p = profile();
    assert!(r.coders.admit(&p).is_ok());
    // The tool of this profile is gone: the message has the link, and no child exists.
    r.settings.write().unwrap().patch(json!({"coders": {"claudeBinary": r.dir.path().join("nope").display().to_string()}})).unwrap();
    let why = r.coders.admit(&p).unwrap_err();
    assert!(why.contains("is not installed") && why.contains("https://example.invalid/install"), "{why}");
    let before = r.agent.store().list().await.unwrap().len();
    assert!(r.agent.start_coder(r.request("x")).await.unwrap_err().to_string().contains("is not installed"));
    assert_eq!(r.agent.store().list().await.unwrap().len(), before, "nothing was created");
    // Installed, but a version whose help does not print what the adapter uses.
    script(r.dir.path(), "old-coder", "case \"$1\" in --version) echo '0.1';; *) echo 'nothing useful';; esac");
    r.settings.write().unwrap().patch(json!({"coders": {"claudeBinary": r.dir.path().join("old-coder").display().to_string()}})).unwrap();
    r.coders.tool_state(CoderTool::Claude, true);
    let why = r.coders.admit(&p).unwrap_err();
    assert!(why.contains("not supported") && why.contains("--fake-option"), "{why}");
    // The cap: starts per minute.
    r.settings.write().unwrap().patch(json!({"coders": {"claudeBinary": r.dir.path().join("fake-coder").display().to_string(), "launchesPerMinute": 2}})).unwrap();
    // One start was counted above; a refused one (not installed, not supported) is not counted.
    assert!(r.coders.admit(&p).is_ok());
    assert!(r.coders.admit(&p).unwrap_err().contains("2 coder runs started in the last minute"));
}

#[tokio::test]
async fn the_list_shows_each_tool_with_its_state_and_codex_which_is_not_installed() {
    let r = rig().await;
    let view = super::super::http::view(&r.coders).await;
    let tools = view["tools"].as_array().unwrap();
    assert_eq!(tools.iter().map(|t| (t["tool"].as_str().unwrap(), t["state"].as_str().unwrap())).collect::<Vec<_>>(), [("claude", "installed"), ("agy", "not_installed"), ("opencode", "not_installed"), ("codex", "not_installed")]);
    assert_eq!(tools[0]["version"], "9.9.9 (fake)");
    assert_eq!(view["profiles"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), ["claude-plan", "claude-edit", "claude-research", "agy-plan", "agy-edit", "opencode-plan", "opencode-edit", "codex-plan", "codex-edit"], "the profiles of the tools this build has");
    assert!(view["profiles"].as_array().unwrap().iter().all(|p| p["skipPermissions"] == false), "no shipped profile skips a tool's checks");
    assert_eq!(view["defaultProfile"], "claude-edit");
    let _ = Duration::from_secs(1);
}

#[tokio::test]
async fn the_test_of_the_page_probes_and_a_run_of_it_uses_the_plan_profile_in_a_new_folder() {
    let r = rig().await;
    r.tool(&format!("pwd > $OUT/cwd\n{}", "echo '{\"k\":\"final\",\"ok\":true,\"text\":\"OK\"}'"));
    let probe = r.coders.test(CoderTool::Claude, false).await;
    assert_eq!((probe.installed, probe.version.as_deref(), probe.ok), (true, Some("9.9.9 (fake)"), None), "the probe starts no job");
    assert!(!r.out("stdin").exists());
    let run = r.coders.test(CoderTool::Claude, true).await;
    assert_eq!((run.ok, run.reply.as_deref()), (Some(true), Some("OK")), "{run:?}");
    assert_eq!(std::fs::read_to_string(r.out("stdin")).unwrap(), "Reply with the single word OK.");
    assert!(std::fs::read_to_string(r.out("args")).unwrap().contains(" plan "), "the plan profile");
    let cwd = std::fs::read_to_string(r.out("cwd")).unwrap();
    assert!(!cwd.trim().is_empty() && !cwd.contains(&r.project.display().to_string()), "a new temporary folder: {cwd}");
    r.tool("echo 'login first' >&2\nexit 1");
    let failed = r.coders.test(CoderTool::Claude, true).await;
    assert_eq!(failed.ok, Some(false));
    assert!(failed.error.unwrap().contains("login first"), "which step failed and why");
}

/// A test daemon (`scripts/daemon_lib.py` sets the seam) never finds the owner's real tools: every tool without a binary of its
/// own is the missing program, so a ready ticket's plan run cannot start the real Claude Code (factory.md section 5).
#[tokio::test]
async fn a_test_daemon_never_finds_the_real_tools() {
    let _seam = crate::seams::test_guard();
    let r = rig().await;
    std::env::set_var("KAGENT_FAKE_CODER_BIN", "/nonexistent/kagent-coder");
    let cfg = r.coders.settings();
    let state = r.coders.tool_state(CoderTool::Codex, true);
    std::env::remove_var("KAGENT_FAKE_CODER_BIN");
    assert_eq!(cfg.codex_binary, "/nonexistent/kagent-coder", "no binary of its own: the missing program");
    assert_eq!(cfg.claude_binary, r.dir.path().join("fake-coder").display().to_string(), "a binary the settings name is kept");
    assert!(!state.installed);
    assert_eq!(r.coders.settings().codex_binary, "", "without the seam: the setting as it is");
}
