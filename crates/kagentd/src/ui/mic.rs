//! `ui voice_start` turns the microphone on (security review 1 of #309, V1): in KAgent's own window the page is granted the
//! microphone without a prompt, so a model's call alone could start it, even with the window in the tray. It asks in every mode
//! (`full_asks`, a card with no Always), runs only where the owner is (`owner_only`: refused from Telegram, an outside agent, a task,
//! a workflow and a subagent, and not offered there: `kagent_core::agent::attended`), and says how many open pages it was sent to.
//! `voice_stop` stays free: it only ends what the owner started.

use kagent_core::tool::{CallAssessment, ToolOutput};

/// The reason on its card.
pub const REASON: &str = "turns the microphone on: asks every time, only where you are";

/// The assessment of `action`: `voice_start` asks every time and only where the owner is; the others as they are.
pub fn assess(action: &str, mut a: CallAssessment) -> CallAssessment {
    if action == "voice_start" {
        a.full_asks = true;
        a.owner_only = true;
        a.needs_approval = true;
        a.read_only = false;
        a.ask_reason = Some(REASON.into());
    }
    a
}

/// Send `voice_start` to the open pages, if any: the answer says how many.
pub fn start(hub: &super::UiHub) -> ToolOutput {
    let pages = hub.fresh().len();
    answer(pages, pages > 0 && hub.command("voice_start", serde_json::json!({})))
}

/// The answer once the command went out to `pages` open pages (the pages that reported in the last 30 s): whether one of them really
/// started the microphone is not known here.
pub fn answer(pages: usize, sent: bool) -> ToolOutput {
    match (pages, sent) {
        (0, _) | (_, false) => ToolOutput::error("no KAgent page is open, so the microphone was not started (the owner can open it from the menu)"),
        (1, true) => ToolOutput::ok("voice_start sent to 1 open page; whether the microphone started shows in ui state"),
        (n, true) => ToolOutput::ok(format!("voice_start sent to {n} open pages; whether the microphone started shows in ui state")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{UiHub, UiTool};
    use kagent_core::permission::{Decision, PermissionEngine, PermissionMode};
    use kagent_core::tool::{Tool, ToolContext};
    use serde_json::json;
    use std::time::Duration;

    /// V1: the microphone never starts on a model's word alone: a card in every mode, `full` too, never remembered, only where the
    /// owner is; `voice_stop` stays free.
    #[test]
    fn voice_start_asks_in_every_mode_and_only_where_the_owner_is() {
        let (tx, _rx) = tokio::sync::broadcast::channel(8);
        let t = UiTool::new(UiHub::new(tx));
        let a = t.assess(&json!({"action": "voice_start"}));
        assert!(a.full_asks && a.owner_only && a.needs_approval && !a.read_only, "{a:?}");
        for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
            match PermissionEngine::new(mode, vec![]).evaluate("s", "ui", &a) {
                Decision::Ask { reason } => assert_eq!(reason, REASON),
                d => panic!("{mode:?}: {d:?}"),
            }
        }
        let stop = t.assess(&json!({"action": "voice_stop"}));
        assert!(!stop.full_asks && !stop.owner_only && !stop.needs_approval, "{stop:?}");
        assert!(matches!(PermissionEngine::new(PermissionMode::Ask, vec![]).evaluate("s", "ui", &stop), Decision::Allow { .. }));
    }

    /// It says how many open pages it was sent to, and that no page is open when none reported.
    #[tokio::test]
    async fn voice_start_says_how_many_pages_it_was_sent_to() {
        let (tx, _rx) = tokio::sync::broadcast::channel(8);
        let hub = UiHub::new(tx);
        let t = UiTool::new(hub.clone());
        let ctx = ToolContext::standalone(Duration::from_secs(5), 10_000);
        let out = t.call(json!({"action": "voice_start"}), ctx.clone()).await.unwrap();
        assert!(out.is_error && out.content.starts_with("no KAgent page is open"), "{}", out.content);
        hub.report(&json!({"state": {"tab": "a", "view": "chat"}}));
        hub.report(&json!({"state": {"tab": "b", "view": "voice"}}));
        let out = t.call(json!({"action": "voice_start"}), ctx).await.unwrap();
        assert_eq!(out.content, "voice_start sent to 2 open pages; whether the microphone started shows in ui state");
    }
}
