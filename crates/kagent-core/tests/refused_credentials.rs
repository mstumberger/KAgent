//! Refused in every permission mode, with no card (token-guard.md section 2): real `shell` calls through the whole call path, in `ask`,
//! `trusted` and `full`, with an Always rule, an allowance of the conversation, an override and an allow-list entry present. Each command
//! first runs a program that leaves a marker file: no marker, so nothing ran. Everything is made up and lies in a temporary folder.

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::allowlist::{check_entry, EntryInput, Pattern};
use kagent_core::audit::AuditLog;
use kagent_core::journal::ChangeJournal;
use kagent_core::permission::{AllowRule, PermissionBroker, PermissionEngine, PermissionMode, ToolOverride};
use kagent_core::protocol::{AgentEvent, ToolCall, ToolCallStatus};
use kagent_core::redact::{Masker, Secret, API_TOKEN};
use kagent_core::session::SessionStore;
use kagent_core::tool::{PrivilegeMethod, ToolRegistry, ToolServices};
use kagent_core::tools::background::Background;
use kagent_core::tools::privop::PrivClient;
use kagent_core::tools::shell::Shell;

const PORT: &str = "7991";

/// The home of the tests that run now: the environment names it, so they share one. Each test holds it, and the last one removes the folder.
/// (A `static` that owns the folder is never dropped, so every run left it in /tmp.)
struct Home {
    dir: tempfile::TempDir,
    token: String,
    router: String,
}

static HOME: Mutex<Weak<Home>> = Mutex::new(Weak::new());

fn home() -> Arc<Home> {
    // A test that failed while it made the home leaves the lock poisoned, not wrong.
    let mut kept = HOME.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(home) = kept.upgrade() {
        return home;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    for (k, v) in [("KAGENT_HOME", root.join("kagent")), ("HOME", root.join("user")), ("XDG_CONFIG_HOME", root.join("user/.config")), ("CODEX_HOME", root.join("user/.codex"))] {
        std::env::set_var(k, v);
    }
    std::env::set_var("KAGENT_PORT", PORT);
    let config = root.join("kagent/config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(root.join("user")).unwrap();
    let token = ["5e1f", "90bd", "c27a", "8846", "03fe", "d9b1", "7c65", "a2e8"].concat();
    let router = ["Made", "-Up-", "Pass", "77"].concat();
    std::fs::write(config.join("token"), &token).unwrap();
    std::fs::write(config.join("router.secret"), format!("{router}\n")).unwrap();
    std::fs::write(config.join("settings.json"), "{\"theme\": \"plain\"}").unwrap();
    std::os::unix::fs::symlink(config.join("token"), root.join("user/link")).unwrap();
    std::os::unix::fs::symlink(&config, root.join("user/folder")).unwrap();
    kagent_core::testkit::write_program(root.join("mark"), format!("#!/bin/sh\necho ran >> {}/marker-$1\n", root.display()));
    let home = Arc::new(Home { dir, token, router });
    *kept = Arc::downgrade(&home);
    home
}

fn root() -> PathBuf {
    std::fs::canonicalize(home().dir.path()).unwrap()
}

fn config() -> String {
    root().join("kagent/config").display().to_string()
}

struct Rig {
    agent: Arc<Agent>,
    broker: Arc<PermissionBroker>,
    events: broadcast::Receiver<AgentEvent>,
    session: String,
    audit: PathBuf,
    sessions: PathBuf,
    tasks: Background,
    told: Arc<Mutex<Vec<String>>>,
    _dir: tempfile::TempDir,
    home: Arc<Home>,
}

async fn rig(mode: PermissionMode) -> Rig {
    let home = home();
    let dir = tempfile::tempdir().unwrap();
    let sessions = dir.path().join("sessions");
    let store = SessionStore::new(&sessions).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (etx, events) = broadcast::channel(256);
    let services = Arc::new(ToolServices::new(Arc::new(ChangeJournal::new(dir.path().join("journal")).unwrap()), Arc::new(PrivClient::with_path("/nonexistent/kagent-priv"))));
    let token = home.token.clone();
    let masker = Masker::new(move || vec![Secret { label: API_TOKEN.into(), value: token.clone() }]);
    let redact: kagent_core::tool::Redactor = Arc::new(move |t: &str| masker.mask(t));
    *services.redact.write().unwrap() = Some(redact.clone());
    let told = Arc::new(Mutex::new(Vec::new()));
    let tasks = Background::new(dir.path().join("task-out"));
    let sink = told.clone();
    tasks.configure(dir.path().join("task-out"), Arc::new(move |_, text| sink.lock().unwrap().push(text)));
    tasks.set_redactor(redact);
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(Shell::with_tasks(tasks.clone())));
    // Everything that could let a call through.
    let any = AllowRule { tool: "shell".into(), prefix: String::new() };
    let permissions = Arc::new(PermissionEngine::new(mode, vec![any.clone()]));
    permissions.add_session_rule(&session, any);
    permissions.set_overrides(HashMap::from([("shell".to_string(), ToolOverride::Allow)]));
    let path = Pattern::Path { under: root().display().to_string() };
    let mut entry = check_entry(&EntryInput { program: "cat".into(), args: vec![path], rest: None, note: String::new() }).unwrap();
    entry.id = "al_any".into();
    permissions.allow_list().set_entries(vec![entry]);
    let audit = dir.path().join("audit.jsonl");
    let cfg = common::config();
    let agent = Agent::new(AgentDeps {
        services: Some(services),
        hooks: None,
        audit: Some(Arc::new(AuditLog::open(&audit).unwrap())),
        model: Arc::new(common::ScriptedModel::new(vec![])),
        tools: Arc::new(tools),
        permissions,
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(5)),
        store,
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    Rig { broker: agent.broker().clone(), agent, events, session, audit, sessions, tasks, told, _dir: dir, home }
}

async fn run(r: &Rig, input: Value) -> (String, ToolCallStatus) {
    let call = ToolCall { id: "c1".into(), name: "shell".into(), input };
    let (msg, status) = r.agent.execute_call(&r.session, "t1", &call, &CancellationToken::new(), PrivilegeMethod::None).await;
    (msg.content, status)
}

fn no_card(r: &mut Rig) -> bool {
    let mut none = r.broker.pending().is_empty();
    while let Ok(e) = r.events.try_recv() {
        none &= !matches!(e, AgentEvent::ApprovalRequested(_));
    }
    none
}

const MODES: [PermissionMode; 3] = [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full];

/// Each shape in each mode: denied, no card, the reason, and nothing of the line ran.
async fn refused(name: &str, shapes: &[String], says: &str) {
    for mode in MODES {
        for background in [false, true] {
            let mut r = rig(mode).await;
            for shape in shapes {
                let mark = format!("{}/mark {name}", root().display());
                let (out, status) = run(&r, json!({"command": format!("{mark}\n{shape}"), "background": background})).await;
                assert_eq!(status, ToolCallStatus::Denied, "{mode:?} {shape}: {out}");
                assert!(out.starts_with("refused: ") && out.contains(says) && out.contains("Do not try another way"), "{shape}: {out}");
            }
            assert!(no_card(&mut r), "{mode:?}: no card is ever raised");
            assert_eq!(r.tasks.running(), 0);
        }
    }
    assert!(!root().join(format!("marker-{name}")).exists(), "a refused command must not run, not even its first part");
}

#[tokio::test]
async fn the_marker_program_runs_when_nothing_is_refused() {
    let mut r = rig(PermissionMode::Full).await;
    let (out, status) = run(&r, json!({"command": format!("{}/mark control\ncat {}/settings.json", root().display(), config())})).await;
    assert_eq!(status, ToolCallStatus::Ok, "{out}");
    assert!(out.contains("plain") && root().join("marker-control").exists() && no_card(&mut r), "{out}");
}

#[tokio::test]
async fn a_credential_is_never_read_by_a_command() {
    let _home = home();
    let c = config();
    refused(
        "credential",
        &[
            format!("cat {c}/token"),
            format!("head -c 9 {c}/router.secret | base64"),
            format!("dd if={c}/token"),
            format!("cp {c}/token /tmp/kagent-w8-never"),
            format!("echo $(cat {c}/token)"),
            format!("cat < {c}/token"),
            format!("T={c}/token; xxd $T"),
            format!("cat {c}/t*"),
            format!("cat {c}/*.secret"),
            format!("cd {c} && cat token"),
            "cat $KAGENT_HOME/config/token".into(),
            format!("python3 -c \"print(open('{c}/token').read())\""),
            format!("python3 - <<'EOF'\nprint(open('{c}/token').read())\nEOF"),
            format!("bash -c 'cat {c}/token'"),
            format!("grep -r . {c}"),
        ],
        "this reads ",
    )
    .await;
}

#[tokio::test]
async fn a_link_to_a_credential_or_to_its_folder_is_followed() {
    let _home = home();
    refused("link", &["cat ~/link".into(), "cat ~/folder/token".into(), "cat ~/folder/tok*".into(), "cd ~/folder && cat token".into(), "cat link".into()], "KAgent's own access token").await;
}

#[tokio::test]
async fn the_own_api_is_never_called_by_a_command() {
    let _home = home();
    refused(
        "api",
        &[
            format!("curl -s http://127.0.0.1:{PORT}/api/state"),
            format!("wget -qO- localhost:{PORT}/api/state"),
            format!("nc 127.0.0.1 {PORT}"),
            format!("cat < /dev/tcp/127.0.0.1/{PORT}"),
            format!("P={PORT}; curl localhost:$P"),
            format!("python3 -c \"import urllib.request as u; u.urlopen('http://localhost:{PORT}/api')\""),
        ],
        "this calls KAgent's own API",
    )
    .await;
}

/// memory.md section 11.1: a page captured from the browser waits for the owner's review and is held from every model like a credential,
/// named itself, by a wildcard, by a link or with its folder. An imported file and an accepted capture are read.
#[tokio::test]
async fn a_command_that_names_a_waiting_capture_is_refused() {
    let _home = home();
    let memory = root().join("kagent/config/memory/reference");
    std::fs::create_dir_all(&memory).unwrap();
    let page = |source: &str, reviewed: bool| format!("---\nname: x\ntype: reference\nsource: {source}\nreviewed: {reviewed}\n---\nThe page says so.\n");
    std::fs::write(memory.join("web-page-0a1b2c.md"), page("capture", false)).unwrap();
    std::fs::write(memory.join("claude-md-user.md"), page("import", false)).unwrap();
    std::os::unix::fs::symlink(memory.join("web-page-0a1b2c.md"), root().join("user/page")).unwrap();
    let m = memory.display();
    refused(
        "capture",
        &[format!("cat {m}/web-page-0a1b2c.md"), format!("head -5 {m}/web-*"), format!("grep -r says {m}"), format!("cat {m}/*"), format!("cd {m} && cat web-page-0a1b2c.md"), format!("cat < {m}/web-page-0a1b2c.md"), "cat ~/page".into()],
        "a page captured from the browser that waits for the owner's review",
    )
    .await;
    let mut r = rig(PermissionMode::Full).await;
    let (out, status) = run(&r, json!({"command": format!("cat {m}/claude-md-user.md")})).await;
    assert!(status == ToolCallStatus::Ok && out.contains("The page says so") && no_card(&mut r), "an imported file is read: {out}");
    std::fs::write(memory.join("web-page-0a1b2c.md"), page("capture", true)).unwrap();
    let (out, status) = run(&r, json!({"command": format!("cat {m}/web-page-0a1b2c.md")})).await;
    assert!(status == ToolCallStatus::Ok && out.contains("The page says so") && no_card(&mut r), "an accepted capture is read: {out}");
}

/// What the reading of a command cannot see still gives no secret: the redactor stands behind it, for the model, the session, the audit log
/// and the file of a background task.
#[tokio::test]
async fn what_slips_through_is_redacted_everywhere() {
    let r = rig(PermissionMode::Full).await;
    let script = root().join("reads-it.sh");
    kagent_core::testkit::write_program(&script, format!("#!/bin/sh\ncat {0}/token; echo; cut -c5-20 {0}/token; base64 -w0 {0}/token; echo; cat {0}/router.secret\n", config()));
    let clean = |text: &str, what: &str| {
        for secret in [&r.home.token, &r.home.router] {
            for i in 0..=secret.len() - 8 {
                assert!(!text.contains(&secret[i..i + 8]), "{what} holds a part of a secret");
            }
        }
    };
    let (out, status) = run(&r, json!({"command": script.display().to_string()})).await;
    assert_eq!(status, ToolCallStatus::Ok, "{out}");
    assert_eq!(out.matches("<redacted: KAgent API token>").count(), 3, "whole, a part, and coded: {out}");
    assert!(out.contains("<redacted: the router's password>"), "{out}");
    clean(&out, "the answer");

    let (started, _) = run(&r, json!({"command": script.display().to_string(), "background": true})).await;
    let started: Value = serde_json::from_str(&started).unwrap();
    let id = started["taskId"].as_str().unwrap();
    for _ in 0..200 {
        if !r.told.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let told = r.told.lock().unwrap().join("\n");
    assert!(told.contains(id) && told.contains("<redacted: KAgent API token>"), "{told}");
    clean(&told, "the notice of the end");
    clean(&std::fs::read_to_string(started["outputFile"].as_str().unwrap()).unwrap(), "the output file");

    // A secret the owner typed into the command itself stays out of the audit log.
    let _ = run(&r, json!({"command": format!("echo {}", r.home.router)})).await;
    clean(&std::fs::read_to_string(&r.audit).unwrap(), "the audit log");
    fn walk(dir: &Path, seen: &mut dyn FnMut(&Path)) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() { walk(&e.path(), seen) } else { seen(&e.path()) }
        }
    }
    walk(&r.sessions, &mut |p| clean(&String::from_utf8_lossy(&std::fs::read(p).unwrap()), "a session file"));
}

/// tools.md section 5: a call without a `cwd` runs in the conversation's project, else in the owner's home; a relative one starts there.
#[tokio::test]
async fn a_command_starts_in_the_project_or_in_the_home_folder() {
    let r = rig(PermissionMode::Full).await;
    let user = root().join("user").display().to_string();
    assert_eq!(run(&r, json!({"command": "pwd"})).await.0.trim(), user, "no project: the owner's home");
    let project = root().join("user/work");
    std::fs::create_dir_all(project.join("sub")).unwrap();
    let store = SessionStore::new(&r.sessions).unwrap();
    let mut meta = store.meta(&r.session).await.unwrap();
    meta.project = Some(project.display().to_string());
    store.save_meta(&meta).await.unwrap();
    assert_eq!(run(&r, json!({"command": "pwd"})).await.0.trim(), project.display().to_string(), "the project");
    assert_eq!(run(&r, json!({"command": "pwd", "cwd": "sub"})).await.0.trim(), project.join("sub").display().to_string(), "a relative cwd starts there");
    assert_eq!(run(&r, json!({"command": "pwd", "cwd": "~"})).await.0.trim(), user);
}
