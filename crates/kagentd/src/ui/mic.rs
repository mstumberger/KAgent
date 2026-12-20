//! The microphone is never turned on by a model (voice-audio.md section 4, rule 2). `ui voice_start` was a card the owner could accept
//! (security review 1 of #309, V1); with the daemon's own audio (`voice.audio = daemon`) the page would post to the daemon on a model's
//! word, so the action is gone from the tool's enum and its description and refused here, at execution, for a caller that sends it
//! anyway. The owner starts it: the Listen button, the tray, the hotkey, the plasmoid. `voice_stop` stays free: it only ends what the
//! owner started.

/// What a call of the removed action answers.
pub const REFUSED: &str = "the microphone is turned on only by the owner (the Listen button, the tray or a hotkey), never by a tool; ui voice_stop still ends a session";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{UiHub, UiTool};
    use kagent_core::permission::{Decision, PermissionEngine, PermissionMode};
    use kagent_core::tool::{Tool, ToolContext};
    use serde_json::json;
    use std::time::Duration;

    fn tool() -> (UiTool, tokio::sync::broadcast::Receiver<kagent_core::protocol::AgentEvent>) {
        let (tx, rx) = tokio::sync::broadcast::channel(8);
        (UiTool::new(UiHub::new(tx)), rx)
    }

    /// The schema and the description do not offer `voice_start` to a model.
    #[test]
    fn the_tool_does_not_offer_voice_start() {
        let (t, _rx) = tool();
        let c = t.contract();
        let actions = c.input_schema["properties"]["action"]["enum"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect::<Vec<_>>();
        assert!(!actions.contains(&"voice_start"), "{actions:?}");
        assert!(actions.contains(&"voice_stop"), "{actions:?}");
        assert!(!c.description.contains("voice_start"), "{}", c.description);
    }

    /// A call with it is an error and sends no `uiCommand`, open page or not.
    #[tokio::test]
    async fn a_call_of_voice_start_is_refused_and_sends_no_command() {
        let (t, mut rx) = tool();
        t.hub.report(&json!({"state": {"tab": "a", "view": "voice"}}));
        let ctx = ToolContext::standalone(Duration::from_secs(5), 10_000);
        let out = t.call(json!({"action": "voice_start"}), ctx).await.unwrap();
        assert!(out.is_error && out.content == REFUSED, "{}", out.content);
        assert!(rx.try_recv().is_err(), "no uiCommand went out");
    }

    /// `voice_stop` stays free.
    #[test]
    fn voice_stop_stays_free() {
        let (t, _rx) = tool();
        let stop = t.assess(&json!({"action": "voice_stop"}));
        assert!(!stop.full_asks && !stop.owner_only && !stop.needs_approval, "{stop:?}");
        assert!(matches!(PermissionEngine::new(PermissionMode::Ask, vec![]).evaluate("s", "ui", &stop), Decision::Allow { .. }));
    }
}
