//! Who confirms a root action, and how (priv-ops.md section 8, the owner's decisions of
//! 2026-12-05): an update, an upgrade or a root shell command asks in every mode; in
//! `full` from voice the spoken confirmation is enough, everywhere else the card is
//! answered by a click, and from unattended places it is refused before any card.

use std::time::Duration;

use super::{ApprovalDecision, ApprovalRequest, ApprovalVia, Origin, PermissionMode};
use crate::session::SessionOrigin;

/// The changes of the network guard that voice confirms like a root action (network-guard.md section 13.4).
pub const GUARD_TOOLS: [&str; 4] = ["router_block_ip", "router_unblock_ip", "network_quarantine", "network_release"];

pub fn is_guard(tool: &str) -> bool {
    GUARD_TOOLS.contains(&tool)
}

/// A spoken yes counts for a root card only this long after the card appeared.
pub const ROOT_VOICE_WINDOW: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RootConfirm {
    /// Not asked at all: this sentence is the answer.
    Refused(String),
    /// A card, answered by a click only.
    Card,
    /// A card the owner's spoken "confirm" answers (`voiceOk`).
    Spoken,
}

/// The sentence for a root action asked from a place nobody watches.
pub fn unattended(place: &str) -> String {
    format!("not executed: a root action (system update, upgrade, the root shell or a capture on this PC) is never started from {place}: nobody is there to confirm it. Tell the owner what you would run; he starts it from the chat or by voice.")
}

/// The decision for a root action asked in `mode` from `origin` (the table of priv-ops.md section 8).
pub fn root_confirmation(mode: PermissionMode, origin: Origin, unsayable: bool) -> RootConfirm {
    match (mode, origin) {
        (_, Origin::Telegram) => RootConfirm::Refused(unattended("Telegram")),
        (_, Origin::Agent) => RootConfirm::Refused(unattended("an outside agent")),
        (PermissionMode::ReadOnly, _) => RootConfirm::Refused("KAgent is in read-only mode; switch the permission mode to run this".into()),
        (PermissionMode::Full, Origin::Voice) if !unsayable => RootConfirm::Spoken,
        _ => RootConfirm::Card,
    }
}

/// The place a session of this origin is, when nobody confirms there (None: the owner is there).
pub fn unattended_session(origin: SessionOrigin) -> Option<&'static str> {
    match origin {
        SessionOrigin::Task => Some("a task or schedule"),
        SessionOrigin::Telegram => Some("Telegram"),
        SessionOrigin::Subagent => Some("a subagent"),
        SessionOrigin::Run => Some("a workflow"),
        SessionOrigin::Chat | SessionOrigin::Voice | SessionOrigin::Alert => None,
    }
}

/// May `decision` answer the card `request` when it came `via`, `age` after the card appeared, with `root_cards` root cards
/// waiting? A denial always may; allowing a root action needs the click, or the voice where the card says so; allowing a card of a
/// project's rule needs the click.
pub(super) fn may_allow(request: &ApprovalRequest, decision: &ApprovalDecision, via: ApprovalVia, age: Duration, root_cards: usize) -> bool {
    if matches!(decision, ApprovalDecision::Deny { .. }) {
        return true;
    }
    // A card of a project's rule (routes.md section 12.12.2): only the click allows it.
    if request.click_only && via != ApprovalVia::Click {
        return false;
    }
    if !request.root_action {
        return true;
    }
    match via {
        ApprovalVia::Click => true,
        ApprovalVia::Voice => request.voice_ok && age <= ROOT_VOICE_WINDOW && root_cards == 1,
        ApprovalVia::Telegram | ApprovalVia::Rule | ApprovalVia::Timeout | ApprovalVia::Cancel => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The confirmation matrix of priv-ops.md section 8: mode x origin.
    #[test]
    fn the_matrix() {
        use PermissionMode::*;
        for mode in [ReadOnly, Ask, Trusted, Full] {
            for origin in [Origin::Chat, Origin::Voice, Origin::Telegram, Origin::Agent] {
                let got = root_confirmation(mode, origin, false);
                let want = match (mode, origin) {
                    (_, Origin::Telegram | Origin::Agent) | (ReadOnly, _) => "refused",
                    (Full, Origin::Voice) => "spoken",
                    _ => "card",
                };
                let name = match got {
                    RootConfirm::Refused(_) => "refused",
                    RootConfirm::Card => "card",
                    RootConfirm::Spoken => "spoken",
                };
                assert_eq!(name, want, "{mode:?} from {origin:?}");
            }
        }
        assert_eq!(root_confirmation(Full, Origin::Voice, true), RootConfirm::Card, "an unsayable command is a card in full too");
        for o in [SessionOrigin::Task, SessionOrigin::Telegram, SessionOrigin::Subagent, SessionOrigin::Run] {
            assert!(unattended_session(o).is_some(), "{o:?}");
        }
        for o in [SessionOrigin::Chat, SessionOrigin::Voice, SessionOrigin::Alert] {
            assert!(unattended_session(o).is_none(), "{o:?}");
        }
    }

    fn card(voice_ok: bool) -> ApprovalRequest {
        ApprovalRequest {
            request_id: "r".into(),
            session_id: "s".into(),
            call_id: "c".into(),
            tool: "package".into(),
            kind: Default::default(),
            input: serde_json::json!({"action": "upgrade"}),
            summary: "upgrade 3 packages".into(),
            reason: String::new(),
            risk: crate::tool::Risk::High,
            privileged: true,
            destructive: false,
            can_remember: false,
            rule_key: String::new(),
            preview: None,
            agent: None,
            root_action: true,
            voice_ok,
            click_only: false,
        }
    }

    #[test]
    fn who_may_allow_a_root_card() {
        let yes = ApprovalDecision::AllowOnce;
        let no = ApprovalDecision::Deny { reason: None };
        let s = Duration::from_secs(1);
        assert!(may_allow(&card(false), &yes, ApprovalVia::Click, s, 1), "the owner's click");
        assert!(!may_allow(&card(false), &yes, ApprovalVia::Voice, s, 1), "outside full the voice cannot");
        assert!(may_allow(&card(true), &yes, ApprovalVia::Voice, s, 1), "full, by voice");
        assert!(!may_allow(&card(true), &yes, ApprovalVia::Voice, ROOT_VOICE_WINDOW + s, 1), "too late");
        assert!(!may_allow(&card(true), &yes, ApprovalVia::Voice, s, 2), "two root cards: answer on the screen");
        for via in [ApprovalVia::Telegram, ApprovalVia::Rule, ApprovalVia::Timeout, ApprovalVia::Cancel] {
            assert!(!may_allow(&card(true), &yes, via, s, 1), "{via:?}");
            assert!(may_allow(&card(true), &no, via, s, 1), "a denial counts from anywhere");
        }
        let mut plain = card(false);
        plain.root_action = false;
        assert!(may_allow(&plain, &yes, ApprovalVia::Telegram, s, 3), "other cards are unchanged");
    }

    #[tokio::test]
    async fn the_broker_enforces_it() {
        let (tx, _rx) = tokio::sync::broadcast::channel(8);
        let broker = super::super::PermissionBroker::new(tx, Duration::from_secs(5));
        let b = broker.clone();
        let waiting = tokio::spawn(async move { b.request_via(card(false), &tokio_util::sync::CancellationToken::new()).await });
        while broker.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        assert!(!broker.resolve("r", ApprovalDecision::AllowOnce, ApprovalVia::Voice), "a spoken yes outside full");
        assert!(!broker.resolve("r", ApprovalDecision::AllowAlways, ApprovalVia::Telegram));
        assert_eq!(broker.pending().len(), 1, "still waiting for the owner");
        assert!(broker.resolve("r", ApprovalDecision::AllowOnce, ApprovalVia::Click));
        assert_eq!(waiting.await.unwrap(), (ApprovalDecision::AllowOnce, ApprovalVia::Click));
    }
}
