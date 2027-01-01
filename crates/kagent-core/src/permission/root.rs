//! Who confirms a root action, and how (priv-ops.md section 8, the owner's decisions of
//! 2026-12-05 and 2026-12-16): an update, an upgrade or a root shell command asks in every mode; in
//! `full` from voice the owner's plain spoken yes is enough (what cannot be read out is said as KAgent's
//! short summary), everywhere else the card is answered by a click, and from unattended places it is
//! refused before any card.

use std::time::Duration;

use super::{ApprovalDecision, ApprovalRequest, ApprovalVia, Origin, PermissionMode};
use crate::session::SessionOrigin;

/// The changes of the network guard that voice confirms like a root action (network-guard.md section 13.4), and the acknowledging of
/// alerts (alerts.md section 1.1): the card goes up first, so the owner's yes counts for the alerts it lists.
pub const GUARD_TOOLS: [&str; 5] = ["router_block_ip", "router_unblock_ip", "network_quarantine", "network_release", "ack_alerts"];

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
    /// A card the owner's spoken yes answers (`voiceOk`).
    Spoken,
}

/// The sentence for a root action asked from a place nobody watches.
pub fn unattended(place: &str) -> String {
    format!("not executed: a root action (system update, upgrade, the root shell or a capture on this PC) is never started from {place}: nobody is there to confirm it. Tell the owner what you would run; he starts it from the chat or by voice.")
}

/// The sentence for a call that only the owner, present, may confirm (`CallAssessment::owner_only`), asked from a place nobody watches.
pub fn owner_only(place: &str, why: Option<&str>) -> String {
    format!("not executed: this is never done from {place}: nobody is there to confirm it{}. Tell the owner what you would do; he does it from the chat or by voice.", why.map(|w| format!(" ({w})")).unwrap_or_default())
}

/// The sentence for a call that runs only where the owner is (`CallAssessment::attended_only`), asked from a place nobody watches.
pub fn attended_only(place: &str, why: Option<&str>) -> String {
    format!("not executed: this is not done from {place} unless the owner allowed it{}. Tell the owner what you would do.", why.map(|w| format!(" ({w})")).unwrap_or_default())
}

/// The decision for a root action asked in `mode` from `origin` (the table of priv-ops.md section 8). In `full` from voice it is
/// spoken whatever the command looks like (the owner's decision of 2026-12-16): what cannot be read out is said as KAgent's summary.
pub fn root_confirmation(mode: PermissionMode, origin: Origin) -> RootConfirm {
    match (mode, origin) {
        (_, Origin::Telegram) => RootConfirm::Refused(unattended("Telegram")),
        (_, Origin::Agent) => RootConfirm::Refused(unattended("an outside agent")),
        (PermissionMode::ReadOnly, _) => RootConfirm::Refused("KAgent is in read-only mode; switch the permission mode to run this".into()),
        (PermissionMode::Full, Origin::Voice) => RootConfirm::Spoken,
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
        SessionOrigin::Mail => Some("a mailbox watch"),
        SessionOrigin::Chat | SessionOrigin::Voice | SessionOrigin::Alert => None,
    }
}

/// How long a card has waited for a spoken answer: from when it went up, or from the end of its spoken question when that came later
/// (`asked_end`, never earlier than the card).
pub(super) fn window_age(went_up: std::time::Instant, asked_end: Option<std::time::Instant>, now: std::time::Instant) -> Duration {
    now.saturating_duration_since(asked_end.map_or(went_up, |e| e.max(went_up)))
}

/// May `decision` answer the card `request` when it came `via`, `age` after the card appeared, with `root_cards` root cards
/// waiting? A denial always may; allowing a root action needs the click, or the voice where the card says so; allowing a card of a
/// project's rule needs the click. `full_voice`: the daemon read the mode `full` at the moment of the owner's spoken answer
/// (`PermissionBroker::resolve_spoken`): only then does a spoken yes allow a card marked `voiceOk` (voice.md section 12, 2026-12-16).
pub(super) fn may_allow(request: &ApprovalRequest, decision: &ApprovalDecision, via: ApprovalVia, age: Duration, root_cards: usize, full_voice: bool) -> bool {
    if matches!(decision, ApprovalDecision::Deny { .. }) {
        return true;
    }
    let spoken_in_full = via == ApprovalVia::Voice && full_voice && request.voice_ok;
    // A card of a project's rule (routes.md section 12.12.2): only the click allows it, or in `full` the owner's spoken yes.
    if request.click_only && via != ApprovalVia::Click && !spoken_in_full {
        return false;
    }
    if !request.root_action {
        return true;
    }
    match via {
        ApprovalVia::Click => true,
        ApprovalVia::Voice => spoken_in_full && age <= ROOT_VOICE_WINDOW && root_cards == 1,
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
                let got = root_confirmation(mode, origin);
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
        // The owner's decision of 2026-12-16: in full from voice a command that cannot be read out is asked too (KAgent's summary).
        assert_eq!(root_confirmation(Full, Origin::Voice), RootConfirm::Spoken, "no fallback to the card in full");
        for o in [SessionOrigin::Task, SessionOrigin::Telegram, SessionOrigin::Subagent, SessionOrigin::Run, SessionOrigin::Mail] {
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
            widens: false,
        }
    }

    #[test]
    fn who_may_allow_a_root_card() {
        let yes = ApprovalDecision::AllowOnce;
        let no = ApprovalDecision::Deny { reason: None };
        let s = Duration::from_secs(1);
        assert!(may_allow(&card(false), &yes, ApprovalVia::Click, s, 1, false), "the owner's click");
        assert!(!may_allow(&card(false), &yes, ApprovalVia::Voice, s, 1, false), "outside full the voice cannot");
        assert!(may_allow(&card(true), &yes, ApprovalVia::Voice, s, 1, true), "full, by voice");
        assert!(!may_allow(&card(true), &yes, ApprovalVia::Voice, s, 1, false), "the mode left full before the answer: the screen");
        assert!(!may_allow(&card(false), &yes, ApprovalVia::Voice, s, 1, true), "a card that went up outside full stays a click");
        assert!(!may_allow(&card(true), &yes, ApprovalVia::Voice, ROOT_VOICE_WINDOW + s, 1, true), "too late");
        assert!(!may_allow(&card(true), &yes, ApprovalVia::Voice, s, 2, true), "two root cards: answer on the screen");
        for via in [ApprovalVia::Telegram, ApprovalVia::Rule, ApprovalVia::Timeout, ApprovalVia::Cancel] {
            assert!(!may_allow(&card(true), &yes, via, s, 1, true), "{via:?}");
            assert!(may_allow(&card(true), &no, via, s, 1, false), "a denial counts from anywhere");
        }
        let mut plain = card(false);
        plain.root_action = false;
        assert!(may_allow(&plain, &yes, ApprovalVia::Telegram, s, 3, false), "other cards are unchanged");
        // A card of a project's rule: a click, or in full the owner's spoken yes on a card asked from his voice.
        let mut ruled = plain.clone();
        ruled.click_only = true;
        assert!(!may_allow(&ruled, &yes, ApprovalVia::Voice, s, 1, true), "not asked from voice in full");
        ruled.voice_ok = true;
        assert!(may_allow(&ruled, &yes, ApprovalVia::Voice, s, 1, true), "his spoken yes in full");
        assert!(!may_allow(&ruled, &yes, ApprovalVia::Voice, s, 1, false), "the mode left full");
        assert!(!may_allow(&ruled, &yes, ApprovalVia::Telegram, s, 1, true), "never Telegram");
    }

    /// The review of 2026-12-17: the 30 s count from the END of the question, not from the card that went up before it.
    #[test]
    fn the_window_counts_from_the_end_of_the_question() {
        let up = std::time::Instant::now();
        let s = |n: u64| Duration::from_secs(n);
        assert_eq!(window_age(up, None, up + s(40)), s(40), "no question: from the card");
        assert_eq!(window_age(up, Some(up + s(15)), up + s(40)), s(25), "from the end of its question");
        assert_eq!(window_age(up + s(15), Some(up), up + s(40)), s(25), "never from before the card");
        assert_eq!(window_age(up, Some(up + s(50)), up + s(40)), s(0));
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
        assert!(!broker.resolve_spoken("r", ApprovalDecision::AllowOnce, true), "a card that went up outside full: the screen");
        assert!(broker.resolve("r", ApprovalDecision::AllowOnce, ApprovalVia::Click));
        assert_eq!(waiting.await.unwrap(), (ApprovalDecision::AllowOnce, ApprovalVia::Click));
    }
}
