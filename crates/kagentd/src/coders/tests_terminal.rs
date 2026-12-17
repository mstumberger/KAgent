//! `POST /api/coders/terminal` (coders.md sections 7.4 and 11, S37): a fake terminal in a temporary folder records what it was given; no
//! real terminal window is opened and no real tool starts. Part of `tests.rs`.

use std::sync::Arc;
use std::time::Instant;

use axum::http::StatusCode;
use kagent_core::agent::children::ChildStatus;
use kagent_core::platform::Desktop;

use super::super::index::tests::{ID_A, ID_B, ID_C};
use super::super::terminal::TerminalBody;
use super::super::transcript::tests::CLAUDE;
use super::history::{conversation, history_rig};
use super::*;

/// The fake terminals: each writes its arguments, one a line, and its folder.
fn terminals(r: &Rig, names: &[&str]) -> PathBuf {
    let dir = r.dir.path().join("term");
    std::fs::create_dir_all(&dir).unwrap();
    for name in names {
        script(&dir, name, &format!("printf '%s\\n' \"$@\" > {out}/term-args\npwd > {out}/term-pwd\n", out = r.dir.path().join("out").display()));
    }
    r.coders.set_terminal_dir(dir.clone());
    dir
}

fn body(tool: &str, id: &str) -> TerminalBody {
    TerminalBody { tool: tool.into(), session_id: id.into(), project: None }
}

async fn args_of(r: &Rig) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(10);
    while !r.out("term-pwd").exists() {
        assert!(Instant::now() < end, "the fake terminal ran");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    std::fs::read_to_string(r.out("term-args")).unwrap().lines().map(str::to_string).collect()
}

#[tokio::test]
async fn the_owners_terminal_opens_in_the_folder_with_the_interactive_line_as_arguments() {
    let r = history_rig().await;
    let app = std::fs::canonicalize(&r.project).unwrap();
    conversation(&r, &app, ID_A, CLAUDE);
    terminals(&r, &["konsole", "gnome-terminal"]);
    assert_eq!(r.coders.open_terminal(&body("claude", &ID_A.to_uppercase()), Desktop::Kde).await, Ok("konsole"));
    let binary = r.dir.path().join("fake-coder").display().to_string();
    assert_eq!(args_of(&r).await, vec!["--workdir".to_string(), app.display().to_string(), "-e".into(), binary.clone(), "--resume".into(), ID_A.into()]);
    assert_eq!(std::fs::read_to_string(r.out("term-pwd")).unwrap().trim(), app.display().to_string());
    std::fs::remove_file(r.out("term-pwd")).unwrap();
    // GNOME's terminal, and Codex's line.
    let dir = r.dir.path().join("home/.codex/sessions/2026/11/11");
    std::fs::create_dir_all(&dir).unwrap();
    let rollout = dir.join(format!("rollout-2026-11-11T10-00-00-{ID_C}.jsonl"));
    std::fs::write(&rollout, super::super::transcript::tests::CODEX.replace("/work/api", &app.display().to_string()).replace("0199A213-81C0-7800-8AA1-BBAB2A035A53", ID_C)).unwrap();
    super::super::index::tests::old(&rollout);
    r.settings.write().unwrap().patch(serde_json::json!({"coders": {"codexBinary": binary.clone()}})).unwrap();
    assert_eq!(r.coders.open_terminal(&body("codex", ID_C), Desktop::Gnome).await, Ok("gnome-terminal"));
    assert_eq!(args_of(&r).await, vec![format!("--working-directory={}", app.display()), "--".into(), binary, "resume".into(), ID_C.into()]);
}

#[tokio::test]
async fn a_terminal_is_refused_for_a_bad_request_an_unknown_id_a_conversation_in_use_or_without_its_folder() {
    let r = history_rig().await;
    let app = std::fs::canonicalize(&r.project).unwrap();
    conversation(&r, &app, ID_A, CLAUDE);
    conversation(&r, &r.dir.path().join("gone"), ID_B, CLAUDE);
    let held = "4444abcd-81c0-7800-8aa1-bbab2a035a53";
    conversation(&r, &app, held, CLAUDE);
    std::fs::create_dir_all(r.dir.path().join("proc/77")).unwrap();
    std::fs::write(r.dir.path().join("proc/77/cmdline"), format!("claude\0--resume\0{held}\0")).unwrap();
    terminals(&r, &["konsole"]);
    let status = |res: Result<&'static str, (StatusCode, String)>| res.map_err(|(s, w)| (s.as_u16(), w)).unwrap_err();
    assert_eq!(status(r.coders.open_terminal(&body("agy", ID_A), Desktop::Kde).await).0, 400, "a tool that does not resume");
    for bad in ["0199a213", "--help", "0199a213-81c0-7800-8aa1-bbab2a035a53;id"] {
        assert_eq!(status(r.coders.open_terminal(&body("claude", bad), Desktop::Kde).await).0, 400, "{bad}");
    }
    assert_eq!(status(r.coders.open_terminal(&body("claude", ID_C), Desktop::Kde).await).0, 404);
    assert_eq!(status(r.coders.open_terminal(&body("codex", ID_A), Desktop::Kde).await).0, 404, "another tool's conversation");
    let gone = status(r.coders.open_terminal(&body("claude", ID_B), Desktop::Kde).await);
    assert!(gone.0 == 409 && gone.1.starts_with("its folder is gone"), "{gone:?}");
    let in_use = status(r.coders.open_terminal(&body("claude", held), Desktop::Kde).await);
    assert!(in_use.0 == 409 && in_use.1.starts_with("in use"), "{in_use:?}");
    let other = TerminalBody { project: Some(r.dir.path().display().to_string()), ..body("claude", ID_A) };
    assert_eq!(status(r.coders.open_terminal(&other, Desktop::Kde).await).0, 400, "a project that is not its folder");
    // A run of KAgent uses it now.
    r.tool("while [ ! -f $OUT/go ]; do sleep 0.05; done\necho '{\"k\":\"final\",\"ok\":true,\"text\":\"done\"}'");
    let child = r.agent.start_coder(CoderRequest { resume: Some(ID_A.into()), ..r.request("go on") }).await.unwrap();
    let running = status(r.coders.open_terminal(&body("claude", ID_A), Desktop::Kde).await);
    assert!(running.0 == 409 && running.1.starts_with("already running"), "{running:?}");
    std::fs::write(r.out("go"), "").unwrap();
    r.wait(&child.id, ChildStatus::Done).await;
    assert!(!r.out("term-args").exists(), "no terminal was opened by any of these");
    // No terminal installed.
    terminals(&r, &[]);
    std::fs::remove_file(r.dir.path().join("term/konsole")).unwrap();
    let none = status(r.coders.open_terminal(&body("claude", ID_A), Desktop::Kde).await);
    assert!(none.0 == 400 && none.1.contains("no terminal found"), "{none:?}");
}

#[tokio::test]
async fn an_agent_token_cannot_open_a_terminal() {
    // The route is the owner's (`guard_api`): an agent token (`at_...`) is 403, anything else 401.
    let owner = Arc::new("owner-token".to_string());
    let app = crate::server::guard_api(axum::Router::new().route("/api/coders/terminal", axum::routing::post(|| async { "opened" })), owner);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    let post = |token: &'static str| client.post(format!("{base}/api/coders/terminal")).bearer_auth(token).json(&serde_json::json!({"tool": "claude", "sessionId": ID_A})).send();
    assert_eq!(post("at_0123456789abcdef").await.unwrap().status().as_u16(), 403);
    assert_eq!(post("wrong").await.unwrap().status().as_u16(), 401);
    assert_eq!(post("owner-token").await.unwrap().status().as_u16(), 200);
}
