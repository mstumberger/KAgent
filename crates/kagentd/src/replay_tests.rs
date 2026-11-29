//! agent-loop.md G.4, the second recording: "show settings" replayed through the loop with the real `ui` tool. The result says the
//! page was shown and that nothing was changed (agent-loop.md B.2): it is not the "sent to the open UI" that read as "the setting changed".

use kagent_core::protocol::ToolCallStatus;
use kagent_core::recording::Recording;
use kagent_core::replay::{replay, ReplayOptions};
use kagent_core::tool::Tool;

use crate::ui::{UiHub, UiTool};

const SHOW_SETTINGS: &str = include_str!("../../kagent-core/tests/sessions/show-settings.json");

#[tokio::test]
async fn show_settings_says_the_page_was_shown_and_nothing_was_changed() {
    let (events, mut rx) = tokio::sync::broadcast::channel(16);
    let tool = UiTool::new(UiHub::new(events));
    // A page is open and takes the command (what a browser tab does when it polls); without one the tool says no UI is open.
    let listener = tokio::spawn(async move { while rx.recv().await.is_ok() {} });
    let rec = Recording::parse(SHOW_SETTINGS).unwrap();
    // The recorded answer of the old wording: "show settings sent to the open UI". Today's tool decides the result, not the file.
    assert_eq!(rec.steps[0].results[0].content, "show settings sent to the open UI");
    let report = replay(&rec, ReplayOptions { real: vec![std::sync::Arc::new(tool) as std::sync::Arc<dyn Tool>], today: None }).await;
    listener.abort();
    assert_eq!(report.calls.len(), 1, "{}", report.render());
    let call = &report.calls[0];
    assert_eq!(call.status, ToolCallStatus::Shown, "{}", report.render());
    assert_eq!(call.output, "shown to the owner: the settings page was opened in the UI. Nothing was changed.");
    assert!(!call.output.contains("sent to the open UI") && report.asked.is_empty(), "the old wording is gone and nobody was asked: {}", report.render());
    assert_eq!(report.answer, "The settings page is open. Nothing was changed.");
}
