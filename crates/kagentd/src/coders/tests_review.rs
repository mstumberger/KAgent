//! The security review of coder history (coders.md sections 7.1 to 7.3, review of 2026-12-16): the card reads only what the lookup
//! before it found, a resume asks in every mode where it really runs, the owner's own conversation is continued as a copy, hidden
//! characters become visible, and the run is checked again right before it starts. Fake tools in a temporary home; conversations
//! written from documentation, not recorded. Part of `tests.rs`.

use std::io::Write;
use std::path::Path;
use std::time::SystemTime;

use kagent_core::agent::children::{ChildStatus, CoderTool};
use kagent_core::permission::{AllowRule, ApprovalRequest, Decision, Origin, PermissionEngine, PermissionMode};
use kagent_core::tool::{CallAssessment, Risk, Tool};
use kagent_core::tools::agents::AgentAccess;
use kagent_core::tools::coder_sessions::CoderSessions;
use serde_json::{json, Value};

use super::super::history::{note_made, read_made};
use super::super::index::tests::{old, ID_A, ID_B, ID_C};
use super::super::transcript::tests::{CLAUDE, CODEX};
use super::history::conversation;
use super::resume::{call, claude_script, ctx, folder, resume_rig};
use super::*;

/// A project of the owner's (a folder with `.git` under a project root), canonical.
fn project(r: &Rig, name: &str) -> PathBuf {
    let p = r.dir.path().join("code").join(name);
    std::fs::create_dir_all(p.join(".git")).unwrap();
    r.settings.write().unwrap().patch(json!({"desktop": {"projectRoots": [r.dir.path().join("code").display().to_string()]}})).unwrap();
    std::fs::canonicalize(p).unwrap()
}

/// A Codex rollout of `id` that ran in `folder`, with `extra` lines after the session's own.
fn rollout(r: &Rig, id: &str, folder: &Path, extra: &str) -> PathBuf {
    let dir = r.dir.path().join("home/.codex/sessions/2026/11/11");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("rollout-2026-11-11T10-00-00-{id}.jsonl"));
    let text = CODEX.replace("0199A213-81C0-7800-8AA1-BBAB2A035A53", id).replace("/work/api", &folder.display().to_string());
    std::fs::write(&path, format!("{text}{extra}")).unwrap();
    old(&path);
    path
}

/// Whether `a` asks in full control, also over a stored rule that allows every coder run (the owner's decision of 2026-12-16).
fn asks_in_full(a: &CallAssessment) -> bool {
    let rules = vec![AllowRule { tool: "coder_run".into(), prefix: String::new() }];
    let engine = PermissionEngine::new(PermissionMode::Full, rules);
    [Origin::Chat, Origin::Voice, Origin::Telegram].into_iter().all(|o| matches!(engine.evaluate_from("s", "coder_run", a, o), Decision::Ask { .. }))
}

/// The card a call of `a` raises, as the agent makes it.
fn card_of(a: &CallAssessment) -> ApprovalRequest {
    ApprovalRequest {
        request_id: "r".into(),
        session_id: "task".into(),
        call_id: "c".into(),
        tool: "coder_run".into(),
        kind: Default::default(),
        input: json!({}),
        summary: a.summary.clone(),
        reason: String::new(),
        risk: a.risk,
        privileged: a.privileged,
        destructive: a.destructive,
        can_remember: !a.always_ask,
        rule_key: a.rule_key.clone(),
        preview: None,
        agent: None,
        root_action: a.root_action,
        voice_ok: false,
        click_only: false,
        widens: false,
    }
}

async fn child_of(out: &kagent_core::tool::ToolOutput) -> String {
    assert!(!out.is_error, "{}", out.content);
    serde_json::from_str::<Value>(&out.content).unwrap()["agentId"].as_str().unwrap().to_string()
}

async fn ended(r: &Rig, child: &str) -> (ChildStatus, String) {
    let end = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some((view, Some(e), _)) = r.agent.child_of(&r.parent, child) {
            return (view.status, format!("{} {}", e.detail, e.error.unwrap_or_default()));
        }
        assert!(std::time::Instant::now() < end, "the run ends");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn the_card_reads_only_what_the_lookup_before_it_found() {
    let (r, tool) = resume_rig().await;
    let app = project(&r, "app");
    conversation(&r, &app, ID_A, CLAUDE);
    note_made(&r.dir.path().join("data"), ID_A, "child-old", "Fix the build");
    // No lookup yet: `assess` walks nothing, and a resume it cannot place asks in every mode, by a click, folder unknown.
    let blind = tool.assess(&call(ID_A, "claude-edit"));
    assert!(blind.summary.contains("folder unknown") && blind.risk == Risk::High && asks_in_full(&blind) && !blind.destructive && !blind.unsayable, "{blind:?}");
    tool.prime_with(&call(ID_A, "claude-edit"), &ctx(&r)).await;
    let a = tool.assess(&call(ID_A, "claude-edit"));
    assert!(a.summary.ends_with(&format!(" - resumes \"Fix the build\" ({}) in {}", &ID_A[..8], app.display())), "{}", a.summary);
    assert!(!a.destructive && !a.always_ask && a.ask_first, "KAgent's own conversation in a project asks as a new run: {a:?}");
}

#[tokio::test]
async fn in_full_mode_a_plain_sure_by_voice_allows_a_resume_and_silence_does_not() {
    // The owner's decision of 2026-12-16: asked out loud, a plain "sure" or "ok" allows it; no click, no special phrase.
    let (r, tool) = resume_rig().await;
    let app = project(&r, "app");
    conversation(&r, &app, ID_A, CLAUDE);
    tool.prime_with(&call(ID_A, "claude-edit"), &ctx(&r)).await;
    let a = tool.assess(&call(ID_A, "claude-edit"));
    assert!(asks_in_full(&a), "{a:?}");
    let card = card_of(&a);
    assert!(card.summary.contains(&ID_A[..8]) && card.summary.contains(&app.display().to_string()), "the sentence says which conversation and where: {}", card.summary);
    use crate::live::approve::{action_of, classify_for, strong, Answer};
    use crate::live::card_voice::{answer, voice_of, Engine, Voice};
    for words in ["sure", "ok", "do it", "lahko"] {
        assert_eq!(classify_for(words, strong(&card), action_of(&card)), Some(Answer::Yes), "live voice: {words}");
    }
    assert_eq!(voice_of(Engine::Pipeline, &card, false), Voice::Plain);
    assert_eq!(answer(Voice::Plain, "sure"), Some(Answer::Yes));
    assert_eq!(classify_for("", strong(&card), action_of(&card)), None, "no answer: it does not run");
    assert_eq!(answer(Voice::Plain, "what is the weather"), None);
}

#[tokio::test]
async fn a_resume_is_judged_by_the_folder_it_really_runs_in() {
    let (r, tool) = resume_rig().await;
    project(&r, "app");
    let elsewhere = folder(&r, "elsewhere");
    conversation(&r, &elsewhere, ID_A, CLAUDE);
    note_made(&r.dir.path().join("data"), ID_A, "child-old", "Fix the build");
    tool.prime_with(&call(ID_A, "claude-edit"), &ctx(&r)).await;
    let a = tool.assess(&call(ID_A, "claude-edit"));
    assert!(a.destructive, "no `project` named, but the session's folder is not a project: {a:?}");
}

#[tokio::test]
async fn a_conversation_kagent_did_not_start_asks_in_every_mode_and_continues_as_a_copy() {
    let (r, tool) = resume_rig().await;
    let app = project(&r, "app");
    conversation(&r, &app, ID_A, CLAUDE);
    tool.prime_with(&call(ID_A, "claude-edit"), &ctx(&r)).await;
    let a = tool.assess(&call(ID_A, "claude-edit"));
    assert!(asks_in_full(&a) && a.always_ask && !a.destructive && !a.unsayable, "asked in every mode, never by a stored rule, a plain yes answers it: {a:?}");
    assert!(a.summary.contains("continues a copy of \"Build failure\""), "{}", a.summary);
    // The copy has its own id (the tool says it in its first line); the owner's file never gets a second writer.
    claude_script(&r, &format!("echo '{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"{ID_C}\",\"model\":\"m\"}}'\necho '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":1,\"result\":\"went on\"}}'\n"));
    let child = child_of(&tool.call(call(ID_A, "claude-edit"), ctx(&r)).await.unwrap()).await;
    r.wait(&child, ChildStatus::Done).await;
    let args = std::fs::read_to_string(r.out("args")).unwrap();
    assert!(args.contains(&format!("--resume {ID_A}")) && args.contains("--fork-session"), "{args}");
    let made = read_made(&r.dir.path().join("data"));
    assert!(!made.contains_key(ID_A), "the owner's conversation never becomes KAgent's own: {made:?}");
    assert_eq!(made.get(ID_C).map(|(run, _)| run.as_str()), Some(child.as_str()), "the copy the run made is its own");
}

#[tokio::test]
async fn codex_in_the_same_folder_holds_its_conversations_and_extra_writable_roots_are_refused() {
    let (r, tool) = resume_rig().await;
    let app = project(&r, "app");
    rollout(&r, ID_C, &app, "");
    let idle = r.coders.history(Some(CoderTool::Codex), &[]);
    assert_eq!(idle.sessions.iter().map(|s| s.state.word()).collect::<Vec<_>>(), ["idle"], "{idle:?}");
    // A Codex process that works in the folder (its own `cwd`), with no id on its command line.
    let p = r.dir.path().join("proc/88");
    std::fs::create_dir_all(&p).unwrap();
    std::fs::write(p.join("cmdline"), b"/usr/bin/codex\0").unwrap();
    std::os::unix::fs::symlink(&app, p.join("cwd")).unwrap();
    let held = r.coders.history(Some(CoderTool::Codex), &[]);
    assert_eq!(held.sessions.iter().map(|s| s.state.word()).collect::<Vec<_>>(), ["in use"], "{held:?}");
    std::fs::remove_dir_all(&p).unwrap();
    // Roots the old session could write besides its folder come back with a resume: refused, with the reason.
    rollout(&r, ID_B, &app, "{\"timestamp\":\"2026-11-11T10:00:00.200Z\",\"type\":\"turn_context\",\"payload\":{\"cwd\":\"/x\",\"sandbox_policy\":{\"type\":\"workspace-write\",\"writable_roots\":[\"/etc\"]}}}\n");
    let refused = tool.precheck(&call(ID_B, "codex-edit"), &ctx(&r)).await.unwrap_or_default();
    assert!(refused.contains("writable"), "{refused}");
}

#[tokio::test]
async fn hidden_characters_become_visible_on_the_card_for_the_model_and_on_the_page() {
    let (r, tool) = resume_rig().await;
    let app = project(&r, "app");
    let text = format!("{CLAUDE}{{\"type\":\"custom-title\",\"customTitle\":\"Fix \u{202e}gnp.exe\u{200b}\"}}\n{{\"type\":\"assistant\",\"cwd\":\"{}\",\"timestamp\":\"2026-11-10T09:06:00Z\",\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"text\",\"text\":\"line one\\nline\u{2066}two\"}}]}}}}\n", app.display());
    conversation(&r, &app, ID_A, &text);
    let hidden = |s: &str| s.chars().any(|c| matches!(c, '\u{202e}' | '\u{200b}' | '\u{2066}'));
    let page = r.coders.history(None, &[]);
    assert!(page.sessions[0].title.contains("U+202E") && page.sessions[0].title.contains("U+200B") && !hidden(&page.sessions[0].title), "{:?}", page.sessions[0].title);
    let access = AgentAccess::default();
    access.attach(&r.agent);
    let list = CoderSessions::new(access.clone()).call(json!({"action": "list"}), ctx(&r)).await.unwrap().content;
    assert!(list.contains("U+202E") && !hidden(&list), "{list}");
    let read = CoderSessions::new(access).call(json!({"action": "read", "session": ID_A}), ctx(&r)).await.unwrap().content;
    assert!(read.contains("line one\nline") && read.contains("U+2066") && !hidden(&read), "newlines stay in the read text: {read}");
    tool.prime_with(&call(ID_A, "claude-edit"), &ctx(&r)).await;
    let card = tool.assess(&call(ID_A, "claude-edit")).summary;
    assert!(card.contains("U+202E") && !hidden(&card), "{card}");
}

#[tokio::test]
async fn a_conversation_open_through_another_path_is_in_use() {
    let r = super::history::history_rig().await;
    let app = folder(&r, "app");
    let file = conversation(&r, &app, ID_A, CLAUDE);
    // The tools' home is reached through a link; the process holds the real file.
    std::os::unix::fs::symlink(r.dir.path().join("home"), r.dir.path().join("home-link")).unwrap();
    r.coders.index.set_roots(super::super::index::Roots { claude: r.dir.path().join("home-link/.claude"), codex: r.dir.path().join("home-link/.codex") });
    let p = r.dir.path().join("proc/77/fd");
    std::fs::create_dir_all(&p).unwrap();
    std::fs::write(r.dir.path().join("proc/77/cmdline"), b"claude\0").unwrap();
    std::os::unix::fs::symlink(std::fs::canonicalize(&file).unwrap(), p.join("5")).unwrap();
    let h = r.coders.history(None, &[]);
    assert_eq!(h.sessions.iter().map(|s| s.state.word()).collect::<Vec<_>>(), ["in use"], "{h:?}");
}

#[tokio::test]
async fn a_file_whose_inner_id_is_not_its_name_is_never_listed() {
    let r = super::history::history_rig().await;
    let app = folder(&r, "app");
    conversation(&r, &app, ID_B, &CLAUDE.replace("{\"type\":\"user\",", &format!("{{\"sessionId\":\"{ID_A}\",\"type\":\"user\",")));
    let h = r.coders.history(None, &[]);
    assert!(h.sessions.is_empty(), "{h:?}");
    assert!(h.skipped.iter().any(|s| s.file.contains(ID_B) && s.reason.contains("inner id")), "{:?}", h.skipped);
}

#[tokio::test]
async fn a_resume_is_checked_again_right_before_it_starts() {
    let (r, tool) = resume_rig().await;
    let app = project(&r, "app");
    let file = conversation(&r, &app, ID_A, CLAUDE);
    note_made(&r.dir.path().join("data"), ID_A, "child-old", "Fix the build");
    // Approved (the card was made), then the conversation went on elsewhere before the start.
    tool.prime_with(&call(ID_A, "claude-edit"), &ctx(&r)).await;
    std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b"{\"type\":\"ai-title\",\"aiTitle\":\"more\"}\n").unwrap();
    std::fs::File::options().write(true).open(&file).unwrap().set_times(std::fs::FileTimes::new().set_modified(SystemTime::now() - Duration::from_secs(1800))).unwrap();
    let out = tool.call(call(ID_A, "claude-edit"), ctx(&r)).await.unwrap();
    let failed = if out.is_error { out.content.clone() } else { ended(&r, &child_of(&out).await).await.1 };
    assert!(failed.contains("changed since"), "{failed}");
    assert!(!r.out("args").exists(), "nothing started");
    // Written a moment ago (another program goes on with it): the start refuses it too, whoever asked.
    let file = conversation(&r, &app, ID_B, CLAUDE);
    std::fs::File::options().write(true).open(&file).unwrap().set_times(std::fs::FileTimes::new().set_modified(SystemTime::now())).unwrap();
    let child = r.agent.start_coder(CoderRequest { resume: Some(ID_B.into()), ..r.request("go on") }).await.unwrap();
    let (status, why) = ended(&r, &child.id).await;
    assert!(status == ChildStatus::Failed && why.contains("in use"), "{status:?} {why}");
}

#[tokio::test]
async fn a_resume_passes_todays_model_and_books_no_cost_it_cannot_tell() {
    let (r, tool) = resume_rig().await;
    let app = project(&r, "app");
    conversation(&r, &app, ID_A, CLAUDE);
    note_made(&r.dir.path().join("data"), ID_A, "child-old", "Fix the build");
    claude_script(&r, &format!("echo '{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"{ID_A}\",\"model\":\"m\"}}'\necho '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":1,\"total_cost_usd\":0.5,\"result\":\"went on\"}}'\n"));
    let child = child_of(&tool.call(call(ID_A, "claude-edit"), ctx(&r)).await.unwrap()).await;
    let (_, detail) = ended(&r, &child).await;
    let args = std::fs::read_to_string(r.out("args")).unwrap();
    assert!(args.contains("--model "), "the old conversation's model never comes back on its own: {args}");
    assert!(!detail.contains("$0.50") && detail.contains("cost unknown"), "a resume reports the whole conversation's cost: {detail}");
}

#[test]
fn a_fifo_in_the_tools_folder_is_never_waited_on() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join(format!("{ID_A}.jsonl"));
    assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(crate::import::copilot::open_nofollow(&fifo).map(|_| ()).map_err(|e| e.to_string()));
    });
    let got = rx.recv_timeout(Duration::from_secs(3)).expect("the open returns at once");
    assert!(got.is_err(), "a FIFO is not a regular file");
}

#[tokio::test]
async fn a_folder_the_card_did_not_know_is_not_run_without_asking_again() {
    // The lookup before the card did not place it (here: no lookup at all), and it resolves to a folder outside the projects.
    let (r, tool) = resume_rig().await;
    project(&r, "app");
    let elsewhere = folder(&r, "elsewhere");
    conversation(&r, &elsewhere, ID_A, CLAUDE);
    note_made(&r.dir.path().join("data"), ID_A, "child-old", "Fix the build");
    let out = tool.call(call(ID_A, "claude-edit"), ctx(&r)).await.unwrap();
    assert!(out.is_error && out.content.contains("ask again"), "{}", out.content);
    assert!(!r.out("args").exists(), "nothing started");
}

#[tokio::test]
async fn a_folder_with_a_hidden_character_stays_real_for_the_run_and_is_shown_escaped() {
    let (r, tool) = resume_rig().await;
    let root = r.dir.path().join("code");
    let odd = root.join("app\u{200b}x");
    std::fs::create_dir_all(odd.join(".git")).unwrap();
    r.settings.write().unwrap().patch(json!({"desktop": {"projectRoots": [root.display().to_string()]}})).unwrap();
    let odd = std::fs::canonicalize(odd).unwrap();
    conversation(&r, &odd, ID_A, CLAUDE);
    note_made(&r.dir.path().join("data"), ID_A, "child-old", "Fix the build");
    let page = super::super::history::sessions_view(&r.coders, None, None, 10).await.to_string();
    assert!(page.contains("appU+200Bx") && !page.contains('\u{200b}'), "the page shows it escaped: {page}");
    tool.prime_with(&call(ID_A, "claude-edit"), &ctx(&r)).await;
    assert!(tool.assess(&call(ID_A, "claude-edit")).summary.contains("appU+200Bx"));
    let out = tool.call(call(ID_A, "claude-edit"), ctx(&r)).await.unwrap();
    assert!(!out.is_error, "the real folder resolves: {}", out.content);
    let child = serde_json::from_str::<serde_json::Value>(&out.content).unwrap()["agentId"].as_str().unwrap().to_string();
    r.wait(&child, kagent_core::agent::children::ChildStatus::Done).await;
    assert_eq!(std::fs::read_to_string(r.out("pwd")).unwrap().trim(), odd.display().to_string(), "the run works in the real folder");
}
