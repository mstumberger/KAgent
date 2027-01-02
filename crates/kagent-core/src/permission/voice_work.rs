//! What a spoken request may not start (factory.md section 4.1): workers, plans and workflow runs. The live speech model hands
//! the owner's words to `hand_off` instead, and a brain turn from voice files a ticket; the work starts from the ready ticket.
//! Enforced here, when the call runs, for every call of `Origin::Voice`: hidden from the live model is not enough.

use super::Origin;

/// The tools a call from voice never runs.
pub const ORCHESTRATION_TOOLS: [&str; 7] = ["agent_run", "coder_run", "workflow_run", "flow_run", "workflow_message", "plan_enter", "plan_exit"];

/// The live model's one way to hand work off (factory.md section 4.3).
pub const HAND_OFF: &str = "hand_off";

/// What the live model is told when it calls one of them (or a work ticket, in the live path).
pub const LIVE_REFUSAL: &str = "not executed: in voice you do not start workers, plans or work tickets yourself. Call hand_off with the owner's exact words: the daemon asks him what is missing, makes the ticket, and the work starts from the ticket.";

/// What a brain turn from voice (`think`, `routed`, pipeline voice) is told.
pub const BRAIN_REFUSAL: &str = "not executed: a spoken request does not start workers or plans directly. File it as a ticket with tickets add (kind, project, done_when and the owner's answers); in a live session the live model's hand_off does the same. The work starts from the ready ticket.";

/// Tools the live speech model is not given (kubernetes.md section 6: a cluster's text would go to its provider); a brain turn from voice has them.
pub const NOT_LIVE_TOOLS: [&str; 4] = ["kube", "security_check", "secret_request", "secret_run"];

/// What the live model is told when it calls one of them.
pub const NOT_LIVE_REFUSAL: &str = "not executed: this tool is not for the live voice. Use think, or tell the owner to ask in the chat.";

/// Tools no turn from voice has at all (security-checks.md section 10): a `think` or pipeline voice turn neither, so no spoken yes
/// ever stands behind one.
pub const NOT_VOICE_TOOLS: [&str; 3] = ["security_check", "secret_request", "secret_run"];

/// What a brain turn from voice is told when it calls one of them.
pub const NOT_VOICE_REFUSAL: &str = "not executed: this tool is not used by voice. Tell the owner to ask in the chat.";

pub fn is_orchestration(name: &str) -> bool {
    ORCHESTRATION_TOOLS.contains(&name)
}

/// The refusal of a call of `name` from `origin`, or `None` when it may go on. `live`: the call is the live model's own (turn id
/// `live`), not one of a brain turn.
pub fn refusal(name: &str, origin: Origin, live: bool) -> Option<&'static str> {
    if live && NOT_LIVE_TOOLS.contains(&name) {
        return Some(NOT_LIVE_REFUSAL);
    }
    if origin == Origin::Voice && NOT_VOICE_TOOLS.contains(&name) {
        return Some(NOT_VOICE_REFUSAL);
    }
    if origin != Origin::Voice || !is_orchestration(name) {
        return None;
    }
    Some(if live { LIVE_REFUSAL } else { BRAIN_REFUSAL })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_orchestration_tool_is_refused_from_voice_only_and_the_text_names_hand_off() {
        for name in ORCHESTRATION_TOOLS {
            for live in [true, false] {
                let why = refusal(name, Origin::Voice, live).unwrap_or_else(|| panic!("{name} from voice"));
                assert!(why.starts_with("not executed:") && why.contains(HAND_OFF), "{name}: {why}");
            }
            for origin in [Origin::Chat, Origin::Telegram, Origin::Agent] {
                assert_eq!(refusal(name, origin, false), None, "{name} from {origin:?} keeps running");
            }
        }
        assert_eq!(refusal("kube", Origin::Voice, true), Some(NOT_LIVE_REFUSAL), "the live model never reads a cluster");
        assert_eq!(refusal("kube", Origin::Voice, false), None, "a brain turn from voice does");
        assert_eq!(refusal("security_check", Origin::Voice, false), Some(NOT_VOICE_REFUSAL), "no voice turn starts a check");
        assert_eq!(refusal("security_check", Origin::Chat, false), None);
        for name in ["agent_wait", "agent_stop", "workflow_stop", "workflow_status", "tickets", "audio_control", "doctor", "packages"] {
            assert_eq!(refusal(name, Origin::Voice, true), None, "{name} is a direct command or a read");
        }
    }
}
