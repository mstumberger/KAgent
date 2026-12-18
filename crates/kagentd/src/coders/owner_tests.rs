//! The owner's coder profiles (coders.md section 3.1): what is accepted, each refusal, the files, the routes' logic with where a
//! profile is used, what reaches the command line, and that the agent has no way in. Fixed parts only: no network, no real tool.

use std::sync::Arc;

use kagent_core::agent::children::{CoderLauncher, CoderMode, CoderTool};
use serde_json::{json, Value};

use super::owner::{OwnerProfile, SKIP_SENTENCE};
use super::owner_http::{apply_delete, apply_put, used_in, Refusal};
use super::tests::{rig, Rig};

fn body(tool: &str) -> Value {
    json!({"description": "careful, with a git repo", "tool": tool, "mode": "edit"})
}

fn put(r: &Rig, name: &str, body: Value) -> Result<Value, Refusal> {
    apply_put(&r.coders, &|_| Vec::new(), name, body)
}

fn bad(result: Result<Value, Refusal>) -> String {
    match result {
        Err(Refusal::Bad(m)) => m,
        other => panic!("expected a refusal of the input, got {other:?}"),
    }
}

fn profile(tool: CoderTool, patch: Value) -> OwnerProfile {
    let mut v = json!({"name": "mine", "description": "d", "tool": tool.id(), "mode": "edit"});
    v.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
    serde_json::from_value(v).unwrap()
}

#[test]
fn only_values_of_the_fixed_tables_are_accepted() {
    let shipped = vec!["claude-edit".to_string()];
    let ok = |t, p: Value| profile(t, p).validate(&shipped);
    assert!(ok(CoderTool::Codex, json!({"flags": [{"flag": "--ephemeral"}, {"flag": "--skip-git-repo-check"}], "env": ["RUST_LOG"], "model": "gpt-5.1-codex:high"})).is_ok());
    assert!(ok(CoderTool::Claude, json!({"flags": [{"flag": "--effort", "value": "xhigh"}, {"flag": "--strict-mcp-config"}]})).is_ok());
    for (tool, patch, why) in [
        (CoderTool::Codex, json!({"flags": [{"flag": "-c", "value": "approval_policy=never"}]}), "is not one Codex may carry"),
        (CoderTool::Codex, json!({"flags": [{"flag": "--add-dir", "value": "/"}]}), "is not one Codex may carry"),
        (CoderTool::Codex, json!({"flags": [{"flag": "--yolo"}]}), "is not one Codex may carry"),
        (CoderTool::Codex, json!({"flags": [{"flag": "--ephemeral", "value": "x"}]}), "takes no value"),
        (CoderTool::Codex, json!({"flags": [{"flag": "--ephemeral"}, {"flag": "--ephemeral"}]}), "there twice"),
        (CoderTool::Claude, json!({"flags": [{"flag": "--effort", "value": "$(id)"}]}), "takes one of low, medium"),
        (CoderTool::Claude, json!({"flags": [{"flag": "--effort"}]}), "takes one of"),
        (CoderTool::Claude, json!({"flags": [{"flag": "--dangerously-skip-permissions"}]}), "is not one Claude Code may carry"),
        (CoderTool::Opencode, json!({"flags": [{"flag": "--effort", "value": "low"}]}), "it has none"),
        (CoderTool::Codex, json!({"model": "-c"}), "model '-c'"),
        (CoderTool::Codex, json!({"model": "a b"}), "model 'a b'"),
        (CoderTool::Codex, json!({"model": "x;rm -rf /"}), "model"),
        (CoderTool::Codex, json!({"model": "m".repeat(101)}), "model"),
        (CoderTool::Codex, json!({"env": ["PATH"]}), "is not one Codex may pass"),
        (CoderTool::Codex, json!({"env": ["OPENAI_API_KEY"]}), "is not one Codex may pass"),
        (CoderTool::Codex, json!({"env": ["CODEX_HOME"]}), "is not one Codex may pass"),
        (CoderTool::Claude, json!({"env": ["RUST_LOG"]}), "is not one Claude Code may pass"),
        (CoderTool::Codex, json!({"env": ["RUST_LOG", "RUST_LOG"]}), "there twice"),
        (CoderTool::Codex, json!({"name": "Mine"}), "lower case letters"),
        (CoderTool::Codex, json!({"name": "claude-edit"}), "taken by a shipped profile"),
        (CoderTool::Codex, json!({"name": "in-place"}), "reserved"),
        (CoderTool::Codex, json!({"name": "test"}), "taken by a shipped profile or a route"),
        (CoderTool::Codex, json!({"description": "  "}), "description"),
        (CoderTool::Codex, json!({"description": "x\u{7}y"}), "description"),
        (CoderTool::Codex, json!({"mode": "plan", "skipPermissions": true}), "needs mode edit"),
    ] {
        let err = ok(tool, patch.clone()).unwrap_err();
        assert!(err.contains(why), "{patch}: {err}");
    }
    // A profile cannot point the tool at another program: there is no field for it.
    for field in ["binary", "command", "path", "args", "cmd"] {
        let v = json!({"name": "mine", "description": "d", "tool": "codex", "mode": "edit", field: "/bin/sh"});
        assert!(serde_json::from_value::<OwnerProfile>(v).is_err(), "{field} is not a field of a profile");
    }
}

#[test]
fn flags_go_after_the_tools_own_and_before_the_stdin_marker() {
    use super::adapter::Adapter;
    let p = profile(CoderTool::Codex, json!({"flags": [{"flag": "--ephemeral"}, {"flag": "--skip-git-repo-check"}]}));
    assert_eq!(p.argv(), ["--ephemeral", "--skip-git-repo-check"]);
    let base: Vec<String> = ["exec", "--json", "-"].iter().map(|s| s.to_string()).collect();
    assert_eq!(super::codex::Codex.with_flags(base, p.argv()), ["exec", "--json", "--ephemeral", "--skip-git-repo-check", "-"]);
    let c = profile(CoderTool::Claude, json!({"flags": [{"flag": "--effort", "value": "high"}]}));
    assert_eq!(super::claude::Claude.with_flags(vec!["-p".into()], c.argv()), ["-p", "--effort", "high"]);
    // The values of the names come from the daemon's environment, never from the profile; a name that is not set passes nothing.
    let e = profile(CoderTool::Codex, json!({"env": ["RUST_LOG", "CODEX_CA_CERTIFICATE"]}));
    assert_eq!(e.env_pairs(|n| (n == "RUST_LOG").then(|| "debug".to_string())), [("RUST_LOG".to_string(), "debug".to_string())]);
}

#[tokio::test]
async fn a_profile_is_made_listed_used_by_a_run_edited_renamed_and_deleted() {
    let r = rig().await;
    let made = put(&r, "codex-careful", json!({"description": "careful", "tool": "codex", "mode": "edit", "model": "gpt-5.1", "flags": [{"flag": "--ephemeral"}]})).unwrap();
    assert_eq!((made["source"].as_str(), made["builtIn"].as_bool(), made["tool"].as_str()), (Some("owner"), Some(false), Some("codex")));
    assert!(r.dir.path().join("config/coders/codex-careful.json").is_file());
    let names: Vec<String> = r.coders.profiles().into_iter().map(|p| p.name).collect();
    assert!(names.ends_with(&["codex-careful".to_string()]) && names.contains(&"codex-edit".to_string()), "{names:?}");
    // It is found by its name and runs with its flags: the command is the tool's, then the fixed flags, then the stdin marker.
    let p = r.coders.profiles().into_iter().find(|p| p.name == "codex-careful").unwrap();
    assert!(!p.skip_permissions && p.model == "gpt-5.1");
    r.settings.write().unwrap().patch(json!({"coders": {"codexBinary": r.dir.path().join("fake-coder").display().to_string()}})).unwrap();
    let (argv, _env, binary) = super::runner::prepare(&r.coders, &p, None, "run-1", None).unwrap();
    assert_eq!(binary, r.dir.path().join("fake-coder"), "the binary is the tool's setting, not the profile's");
    let args = argv.join(" ");
    assert!(args.ends_with("exec --json --sandbox workspace-write --ask-for-approval never --model gpt-5.1 --ephemeral -"), "{args}");
    // A change of the other fields is allowed; the owner's file is the whole truth.
    let edited = put(&r, "codex-careful", json!({"description": "careful 2", "tool": "codex", "mode": "plan"})).unwrap();
    assert_eq!((edited["mode"].as_str(), edited["flags"].as_array().unwrap().len()), (Some("plan"), 0));
    // A shipped profile is read-only: no write, no delete, no rename onto it.
    assert!(matches!(put(&r, "claude-edit", body("claude")), Err(Refusal::Conflict(m, _)) if m.contains("read-only")));
    assert!(matches!(apply_delete(&r.coders, &|_| Vec::new(), "codex-plan"), Err(Refusal::Conflict(..))));
    assert!(bad(put(&r, "x", json!({"description": "d", "tool": "codex", "mode": "edit", "rename": "codex-edit"}))).contains("shipped"));
    // Rename, and a name that is taken.
    put(&r, "other", body("claude")).unwrap();
    assert!(matches!(put(&r, "codex-careful", json!({"description": "d", "tool": "codex", "mode": "edit", "rename": "other"})), Err(Refusal::Conflict(m, _)) if m.contains("exists already")));
    let renamed = put(&r, "codex-careful", json!({"description": "d", "tool": "codex", "mode": "edit", "rename": "codex-moved"})).unwrap();
    assert_eq!(renamed["name"], "codex-moved");
    assert!(!r.dir.path().join("config/coders/codex-careful.json").exists() && r.dir.path().join("config/coders/codex-moved.json").is_file());
    assert!(matches!(put(&r, "ghost", json!({"description": "d", "tool": "codex", "mode": "edit", "rename": "ghost-2"})), Err(Refusal::NotFound(_))));
    assert!(matches!(apply_delete(&r.coders, &|_| Vec::new(), "ghost"), Err(Refusal::NotFound(_))));
    apply_delete(&r.coders, &|_| Vec::new(), "codex-moved").unwrap();
    assert!(!r.coders.profiles().iter().any(|p| p.name == "codex-moved"));
}

#[tokio::test]
async fn a_rename_or_a_delete_of_a_profile_that_something_names_is_refused_with_where() {
    let r = rig().await;
    put(&r, "used-one", body("claude")).unwrap();
    let used = |n: &str| if n == "used-one" { vec![json!({"kind": "workflow", "where": "the own workflow mine"}), json!({"kind": "setting", "where": "the setting coders.defaultProfile"})] } else { Vec::new() };
    let renamed = apply_put(&r.coders, &used, "used-one", json!({"description": "d", "tool": "claude", "mode": "edit", "rename": "used-two"}));
    match renamed {
        Err(Refusal::Conflict(m, list)) => assert!(m.contains("the own workflow mine") && m.contains("coders.defaultProfile") && list.len() == 2, "{m}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(apply_delete(&r.coders, &used, "used-one"), Err(Refusal::Conflict(_, l)) if l.len() == 2));
    assert!(r.dir.path().join("config/coders/used-one.json").is_file(), "nothing was changed");
    // Editing the other fields of a profile in use is allowed.
    assert!(apply_put(&r.coders, &used, "used-one", json!({"description": "new words", "tool": "claude", "mode": "edit"})).is_ok());
}

#[test]
fn where_a_profile_is_used_is_read_from_the_definitions_the_rules_and_the_settings() {
    let known = |_: kagent_core::workflow::Kind, _: &str| true;
    let defs: Vec<(kagent_core::workflow::Definition, bool)> = kagent_core::workflow::shipped::all(&known).into_iter().map(|d| (d, true)).collect();
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap().display().to_string();
    let mut settings = crate::settings::Settings::defaults();
    settings.patch(json!({"projectRules": {"rules": {&folder: {"mode": "allow", "providers": [], "coders": [{"profile": "codex-careful", "sendsTo": "OpenAI, my account"}]}}}, "coders": {"defaultProfile": "codex-careful"}})).unwrap();
    let used = used_in(&defs, &settings, "codex-careful");
    let kinds: Vec<&str> = used.iter().map(|u| u["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["projectRule", "setting"], "{used:?}");
    assert!(used[0]["where"].as_str().unwrap().contains(&folder));
    let coded = defs.iter().find(|(d, _)| d.steps.iter().any(|s| s.worker.as_ref().is_some_and(|w| w.kind == kagent_core::workflow::Kind::Coder))).expect("a shipped workflow with a coder");
    let worker = coded.0.steps.iter().find_map(|s| s.worker.as_ref().filter(|w| w.kind == kagent_core::workflow::Kind::Coder)).unwrap().profile.clone();
    assert!(used_in(&defs, &settings, &worker).iter().any(|u| u["kind"] == "workflow" && u["where"].as_str().unwrap().contains(&coded.0.name)));
    assert!(used_in(&defs, &settings, "nobody").is_empty());
}

#[tokio::test]
async fn skipping_the_tools_checks_needs_the_sentence_and_only_the_owners_edit_profile_gets_the_flag() {
    let r = rig().await;
    let mut b = json!({"description": "no checks", "tool": "codex", "mode": "edit", "skipPermissions": true});
    assert!(bad(put(&r, "yolo", b.clone())).contains("confirmSkip"));
    b["confirmSkip"] = json!("yes");
    assert!(bad(put(&r, "yolo", b.clone())).contains("confirmSkip"));
    b["confirmSkip"] = json!(SKIP_SENTENCE);
    assert_eq!(put(&r, "yolo", b).unwrap()["skipPermissions"], true);
    let p = r.coders.profiles().into_iter().find(|p| p.name == "yolo").unwrap();
    assert!(p.skip_permissions && p.mode == CoderMode::Edit);
    let (argv, _, _) = super::runner::prepare(&r.coders, &p, None, "run-2", None).unwrap();
    assert!(argv.join(" ").contains("--sandbox danger-full-access --ask-for-approval never"));
    assert!(r.coders.profiles().iter().filter(|p| p.skip_permissions).count() == 1, "no shipped profile skips the checks");
}

#[tokio::test]
async fn a_file_that_is_not_valid_is_listed_and_never_used() {
    let r = rig().await;
    let dir = r.dir.path().join("config/coders");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("typo.json", r#"{"name": "typo", "description": "d", "tool": "codex", "mode": "edit", "flagz": []}"#);
    write("liar.json", r#"{"name": "other", "description": "d", "tool": "codex", "mode": "edit"}"#);
    write("badflag.json", r#"{"name": "badflag", "description": "d", "tool": "codex", "mode": "edit", "flags": [{"flag": "-c", "value": "x"}]}"#);
    write("claude-edit.json", r#"{"name": "claude-edit", "description": "d", "tool": "claude", "mode": "edit"}"#);
    write("not-json.json", "{");
    write("fine.json", r#"{"name": "fine", "description": "d", "tool": "codex", "mode": "plan"}"#);
    write("notes.txt", "ignored");
    std::os::unix::fs::symlink("/etc/passwd", dir.join("link.json")).unwrap();
    let loaded = r.coders.owner.load(&r.coders.shipped_names());
    assert_eq!(loaded.profiles.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["fine"]);
    let invalid: Vec<(&str, &str)> = loaded.invalid.iter().map(|i| (i.file.as_str(), i.reason.as_str())).collect();
    assert_eq!(invalid.len(), 6, "{invalid:?}");
    assert!(invalid.iter().any(|(f, why)| *f == "typo.json" && why.contains("flagz")));
    assert!(invalid.iter().any(|(f, why)| *f == "liar.json" && why.contains("file name")));
    assert!(invalid.iter().any(|(f, why)| *f == "badflag.json" && why.contains("not one Codex may carry")));
    assert!(invalid.iter().any(|(f, why)| *f == "claude-edit.json" && why.contains("shipped")));
    assert!(invalid.iter().any(|(f, why)| *f == "link.json" && why.contains("plain file")));
    assert!(!r.coders.profiles().iter().any(|p| p.name == "typo" || p.name == "badflag"));
}

#[tokio::test]
async fn the_agent_has_no_way_to_make_or_change_a_profile() {
    let r = rig().await;
    let before = r.coders.profiles();
    // The `settings` tool: every key under `coders` is protected (a card in every mode), whatever it is called, and a key that holds
    // profiles is read by nothing: a profile exists only as a file in `<config>/coders`.
    for key in ["coders", "coders.profiles", "coders.ownerProfiles", "coders.codexBinary", "coders.defaultProfile"] {
        assert!(crate::settings_tool::keys::is_protected(key), "{key}");
    }
    let _ = r.settings.write().unwrap().patch(json!({"coders": {"profiles": [{"name": "x", "description": "d", "tool": "codex", "mode": "edit"}]}}));
    assert_eq!(r.coders.profiles(), before, "settings make no profile");
    assert!(r.coders.profiles().iter().all(|p| p.name != "x"));
    // A file write by the agent: the folder is protected like the agents' (a card in every mode, never remembered).
    let (config, _) = kagent_core::agent::hooks::protect::dirs();
    assert!(kagent_core::agent::hooks::protect::is_protected(&config.join("coders/mine.json").display().to_string()));
    // The agent API and the MCP server reach the closed list of `/api/agent/*` and of tools, which names no profile route or tool.
    for tool in ["coder_run", "coder_sessions", "coders", "coder_profile"] {
        let group = kagent_core::tools::group_of(tool);
        assert!(crate::agent_api::allow::never(tool) || !crate::agent_api::allow::ELIGIBLE.contains(&group), "{tool} ({group}) is reachable by an outside agent");
    }
}

#[tokio::test]
async fn an_agent_token_is_refused_on_the_owners_routes_where_the_profiles_are() {
    use axum::routing::put as put_route;
    let owner = Arc::new("owner-token".to_string());
    let app = crate::server::guard_api(axum::Router::new().route("/api/coders/{name}", put_route(|| async { "made" }).delete(|| async { "gone" })), owner);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    for token in ["at_0123456789abcdef", "wrong", ""] {
        let res = client.put(format!("{base}/api/coders/x")).bearer_auth(token).json(&body("codex")).send().await.unwrap();
        assert!(matches!(res.status().as_u16(), 401 | 403), "{token}: {}", res.status());
        let res = client.delete(format!("{base}/api/coders/x")).bearer_auth(token).send().await.unwrap();
        assert!(matches!(res.status().as_u16(), 401 | 403), "{token}: {}", res.status());
    }
    assert_eq!(client.put(format!("{base}/api/coders/x")).bearer_auth("owner-token").json(&body("codex")).send().await.unwrap().status().as_u16(), 200);
}
