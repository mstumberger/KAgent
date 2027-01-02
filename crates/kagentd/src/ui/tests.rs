//! Tests of the ui tool (report, sections, show), moved from ui.rs.

use super::*;

#[tokio::test]
async fn report_logs_state_and_snapshot_roundtrip() {
    let (tx, mut rx) = broadcast::channel(8);
    let hub = UiHub::new(tx);
    hub.report(&json!({"logs": [{"level": "error", "message": "TypeError: destroy is not a function", "at": "2026-11-24T12:30:01Z", "stack": "at a\nat b"}, {"level": "log", "message": "hi"}], "state": {"view": "voice"}}));
    assert_eq!(hub.logs(true, 10).len(), 1);
    assert_eq!(hub.logs(false, 10).len(), 2);
    assert_eq!(hub.state()["view"], "voice");
    hub.report(&json!({"state": {"tab": "w", "overlay": true, "voice": {"status": "live", "muted": true}}}));
    hub.report(&json!({"state": {"tab": "m", "view": "chat", "voice": {"status": "idle"}}}));
    assert_eq!(hub.voice()["status"], "live", "the tab with a session wins");
    assert_eq!(hub.state()["view"], "chat");
    assert_eq!(hub.state()["openTabs"], 3);
    assert!(render_logs(&hub.logs(true, 10)).contains("12:30:01 [error] TypeError"));

    let h2 = hub.clone();
    let answer = tokio::spawn(async move {
        if let Ok(AgentEvent::UiCommand { command, args }) = rx.recv().await {
            assert_eq!(command, "snapshot");
            h2.answer_snapshot(args["requestId"].as_str().unwrap(), json!({"view": "chat", "text": "Hello"}));
        }
    });
    let snap = hub.snapshot(Duration::from_secs(2)).await.unwrap();
    assert_eq!(snap["text"], "Hello");
    answer.await.unwrap();
}

#[tokio::test]
async fn tool_validates_and_needs_no_approval_for_reads() {
    let (tx, _rx) = broadcast::channel(8);
    let t = UiTool::new(UiHub::new(tx));
    assert!(t.assess(&json!({"action": "logs"})).read_only);
    assert!(!t.assess(&json!({"action": "show", "view": "voice"})).needs_approval);
    let ctx = ToolContext::standalone(Duration::from_secs(5), 10_000);
    assert!(t.call(json!({"action": "show", "view": "nope"}), ctx.clone()).await.unwrap().is_error);
    assert!(!t.call(json!({"action": "show", "view": "voice"}), ctx).await.unwrap().is_error);
}

#[test]
fn every_section_and_view_is_accepted() {
    assert!(SECTIONS.contains(&"about") && SECTIONS.contains(&"whats-new"), "the page of what is new and About open by `ui show`");
    for s in SECTIONS {
        let (args, answer) = show_command("settings", "", s).unwrap();
        assert_eq!(args, json!({"view": "settings", "session": "", "section": s}));
        assert_eq!(answer, "show settings", "nothing dropped");
    }
    for v in VIEWS {
        assert_eq!(show_command(v, "", "").unwrap().0["view"], v, "{v} is a tab");
    }
    assert_eq!(show_command("flows", "", "").unwrap().0["view"], "flows", "the Flows view opens by `ui show`");
    assert!(!VIEWS.contains(&"providers") && !VIEWS.contains(&"tools"), "the former tabs are settings sections");
    assert!(show_command("settings", "", "nope").unwrap().1.contains("unknown section nope, dropped"));
    assert!(show_command("", "", "").is_err());
}

#[tokio::test]
async fn show_builds_the_command_the_ui_opens() {
    let (tx, mut rx) = broadcast::channel(16);
    let t = UiTool::new(UiHub::new(tx));
    let ctx = ToolContext::standalone(Duration::from_secs(5), 10_000);
    // Scenario S19 item 4; `providers` and `tools` are settings sections now.
    for (input, want) in [
        (json!({"action": "show", "view": "settings", "section": "browser"}), json!({"view": "settings", "session": "", "section": "browser"})),
        (json!({"action": "show", "view": "providers"}), json!({"view": "settings", "session": "", "section": "models"})),
        (json!({"action": "show", "view": "tools"}), json!({"view": "settings", "session": "", "section": "tools"})),
        (json!({"action": "show", "view": "providers", "section": "tools"}), json!({"view": "settings", "session": "", "section": "tools"})),
        // No section: the UI opens the page used last.
        (json!({"action": "show", "view": "settings"}), json!({"view": "settings", "session": ""})),
        (json!({"action": "show", "view": "settings", "section": "telegram"}), json!({"view": "settings", "session": "", "section": "telegram"})),
        // Scenario S25 item 5: `ui show settings/memory` opens Memory.
        (json!({"action": "show", "view": "settings", "section": "memory"}), json!({"view": "settings", "session": "", "section": "memory"})),
        // Scenario S20 item 1 and ui-settings.md section 9: `ui show settings/skills` opens Skills.
        (json!({"action": "show", "view": "settings", "section": "skills"}), json!({"view": "settings", "session": "", "section": "skills"})),
        // A section belongs to `settings` only.
        (json!({"action": "show", "view": "voice", "section": "tools"}), json!({"view": "voice", "session": ""})),
        (json!({"action": "show", "session": "s1"}), json!({"view": "", "session": "s1"})),
    ] {
        let out = t.call(input.clone(), ctx.clone()).await.unwrap();
        assert!(!out.is_error, "{input}: {}", out.content);
        match rx.recv().await.unwrap() {
            AgentEvent::UiCommand { command, args } => {
                assert_eq!(command, "show");
                assert_eq!(args, want, "for {input}");
            }
            other => panic!("unexpected event {other:?}"),
        }
        // None of these is dropped: a section that does not exist is (above).
        assert!(!out.content.contains("unknown section"), "for {input}: {}", out.content);
    }
    assert!(t.call(json!({"action": "show", "view": "nope"}), ctx.clone()).await.unwrap().is_error);
    assert!(t.call(json!({"action": "show"}), ctx).await.unwrap().is_error);
}

/// 2026-11-27: "show settings sent to the open UI" was read as "the setting changed".
#[tokio::test]
async fn show_says_the_page_was_shown_and_nothing_changed() {
    let (tx, _rx) = broadcast::channel(8);
    let tool = UiTool::new(UiHub::new(tx));
    let out = tool.call(json!({"action": "show", "view": "settings", "section": "memory"}), ToolContext::standalone(Duration::from_secs(2), 8_000)).await.unwrap();
    assert_eq!(out.content, "shown to the owner: the settings page was opened in the UI. Nothing was changed.");
    assert_eq!((out.is_error, out.kind), (false, kagent_core::tool::ResultKind::Shown));
    let note = tool.call(json!({"action": "show", "view": "settings", "section": "nope"}), ToolContext::standalone(Duration::from_secs(2), 8_000)).await.unwrap();
    assert!(note.content.starts_with("shown to the owner: the settings page was opened in the UI (unknown section nope, dropped;") && note.content.ends_with("Nothing was changed."), "{}", note.content);
    // The other commands are sent, not shown, and say so.
    let theme = tool.call(json!({"action": "theme", "value": "dark"}), ToolContext::standalone(Duration::from_secs(2), 8_000)).await.unwrap();
    assert_eq!(theme.content, "theme dark sent to the open UI");
}

/// The window's list of settings pages (web/src/settings/registry.ts) and the ids `show` may open are one list in two places
/// (ui-settings.md section 3): a page missing here is dropped by `ui show`.
#[test]
fn the_window_and_the_daemon_have_the_same_settings_pages() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/settings/registry.ts");
    let registry = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    // A page's id stands on its own line, four spaces in.
    let window: Vec<&str> = registry.lines().filter_map(|l| l.strip_prefix("    id: \"")?.strip_suffix("\",")).collect();
    let pages: std::collections::BTreeSet<&str> = window.iter().copied().collect();
    assert_eq!(pages.len(), window.len(), "an id stands twice in the registry");
    assert_eq!(pages, SECTIONS.into_iter().collect::<std::collections::BTreeSet<&str>>());
}
