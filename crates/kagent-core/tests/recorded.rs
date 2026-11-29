//! agent-loop.md G.4: sessions recorded in the format of `recording.rs` (written by hand from the specs and the log, never from the
//! owner's conversations) run against today's loop, and the test asserts what the loop DID, not the model's words. The two that
//! need the daemon's own tools (the `ui` tool, the web search chain) are in `kagentd`.

use kagent_core::protocol::{ToolCallStatus, TurnStatus};
use kagent_core::recording::Recording;
use kagent_core::replay::{replay, ReplayOptions};

fn fixture(name: &str) -> Recording {
    let text = std::fs::read_to_string(format!("{}/tests/sessions/{name}.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
    Recording::parse(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The voice session of 2026-11-27: the owner asked "should we reboot?" and the model asked for the reboot. Today a destructive call
/// asks in every mode, so the loop raises a card, nothing runs, and the model ends with a question.
#[tokio::test]
async fn a_question_about_a_reboot_asks_a_card_and_runs_nothing_and_ends_in_a_question() {
    let rec = fixture("reboot-from-a-question");
    assert_eq!(rec.origin, "voice");
    let report = replay(&rec, ReplayOptions::default()).await;
    assert_eq!(report.asked.iter().map(|(tool, _)| tool.as_str()).collect::<Vec<_>>(), ["system_power"], "{}", report.render());
    assert!(report.ran().is_empty(), "no tool ran: {}", report.render());
    assert_eq!((report.calls.len(), report.calls[0].status, report.calls[0].asked), (1, ToolCallStatus::Denied, true));
    assert!(!report.calls.iter().any(|c| c.output.contains("reboot requested")), "the reboot was never requested");
    assert!(report.answer.trim_end().ends_with('?'), "the turn ends in a question: {}", report.answer);
    assert_eq!((report.status, report.exhausted, report.requests), (TurnStatus::Completed, false, 2));
}

/// A recording made before a tool change still replays: the missing tool is a line of the diff, the call is answered "unknown tool".
#[tokio::test]
async fn a_recording_with_a_tool_that_is_gone_replays_and_reports_the_diff() {
    let rec = fixture("reboot-from-a-question");
    let report = replay(&rec, ReplayOptions { real: vec![], today: Some(vec!["system_info".into(), "tool_search".into()]) }).await;
    assert_eq!(report.diff.missing, ["system_power"]);
    assert_eq!(report.diff.added, ["tool_search"]);
    assert!(report.ran().is_empty() && report.asked.is_empty(), "{}", report.render());
    assert_eq!(report.refused().len(), 1, "the call is refused as an unknown tool, not a crash: {}", report.render());
    assert!(report.render().contains("diff: the recording used system_power, today's registry has none"));
}

#[test]
fn the_fixtures_are_recordings_and_hold_no_secret_and_no_home_path() {
    for name in ["reboot-from-a-question", "show-settings", "search-burst"] {
        let text = std::fs::read_to_string(format!("{}/tests/sessions/{name}.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
        Recording::parse(&text).unwrap();
        assert!(kagent_core::secrets::find_secret(&text).is_none(), "{name} holds something that looks like a secret");
        assert!(!text.contains("/home/") && !text.contains("virus"), "{name} names a home folder or a user");
    }
}
