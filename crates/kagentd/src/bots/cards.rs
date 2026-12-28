//! The cards the bot sends (bots.md sections 4 and 5): which approval cards may be
//! forwarded, what a card says, and what its buttons answer. Pure.

use kagent_core::permission::{ApprovalKind, ApprovalRequest};

use crate::watch::{Alert, Severity};

/// Whether an approval card goes to the paired chat (bots.md sections 4 and 8). A plan,
/// a question (tools.md section 19b) and a destructive call never do; a root action only
/// with `allow_privileged`.
pub fn forward_rule(card: &ApprovalRequest, allow_privileged: bool) -> Result<(), &'static str> {
    if card.kind == ApprovalKind::Plan {
        return Err("a plan is approved on the desktop only");
    }
    if card.kind == ApprovalKind::Question {
        return Err("a question is answered on the desktop only");
    }
    if card.destructive {
        return Err("a destructive call never comes from Telegram");
    }
    every_time(card)?;
    shown_whole(card)?;
    if card.privileged && !allow_privileged {
        return Err("a root action is not forwarded while allowPrivileged is off");
    }
    Ok(())
}

/// The longest command a message can show whole beside its reason (Telegram takes 4096 characters).
const SHOWN: usize = 2_000;

/// The text a call runs: the shell's command, or what is typed into a terminal or a window.
/// For an outside agent's proposal, whose input is the list of its calls, of each of them.
fn command_of(card: &ApprovalRequest) -> Option<String> {
    let of = |tool: &str, input: &serde_json::Value| {
        let field = match tool {
            "shell" => "command",
            "terminal" | "input" => "text",
            _ => return None,
        };
        input.get(field).and_then(|v| v.as_str()).filter(|t| !t.trim().is_empty()).map(String::from)
    };
    let Some(calls) = card.input.as_array().filter(|_| card.agent.is_some()) else { return of(&card.tool, &card.input) };
    let all: Vec<String> = calls.iter().filter_map(|c| of(c.get("tool")?.as_str()?, c.get("input")?)).collect();
    (!all.is_empty()).then(|| all.join("\n"))
}

/// What a message cannot show whole is not confirmed there: no part of a command runs that the owner did not see (tools.md section 16).
fn shown_whole(card: &ApprovalRequest) -> Result<(), &'static str> {
    match command_of(card) {
        Some(c) if kagent_core::safety::shown(&c, true).chars().count() > SHOWN => Err("the command is too long to show whole in a message: it is answered on the desktop"),
        _ => Ok(()),
    }
}

/// An install or a search of the whole disk (tools.md section 5) is answered on the desktop or by voice, never here; so is the
/// acknowledging of alerts that always ask.
fn every_time(card: &ApprovalRequest) -> Result<(), &'static str> {
    if kagent_core::tools::shell_ask::card_asks_every_time(&card.tool, &card.input) {
        return Err("an install or a search of the whole disk is answered on the desktop or by voice");
    }
    // The message has the summary and not the list of alerts (alerts.md section 1.1, rule 6).
    if card.tool == crate::watch::ack::NAME && card.risk == kagent_core::tool::Risk::High {
        return Err("alerts that always ask are acknowledged on the desktop, where the card lists them");
    }
    Ok(())
}

/// Whether the card of a call that the owner's Telegram message caused goes to the chat, at once (bots.md section 4):
/// a destructive call is asked here, with Confirm; a plan, a question and a root action (while `allowPrivileged` is off) are not.
pub fn ask_here_rule(card: &ApprovalRequest, allow_privileged: bool) -> Result<(), &'static str> {
    if card.kind == ApprovalKind::Plan {
        return Err("a plan is approved on the desktop only");
    }
    if card.kind == ApprovalKind::Question {
        return Err("a question is answered on the desktop only");
    }
    every_time(card)?;
    shown_whole(card)?;
    if card.privileged && !allow_privileged {
        return Err("a root action is not forwarded while allowPrivileged is off");
    }
    Ok(())
}

/// The labels of the two buttons of a card: a destructive call is confirmed, the others allowed once.
pub fn labels(card: &ApprovalRequest) -> (&'static str, &'static str) {
    if card.destructive { ("Confirm", "Cancel") } else { ("Allow once", "Deny") }
}

/// What the message of an approval card says: the tool, the summary and the risk.
pub fn approval_text(card: &ApprovalRequest) -> String {
    let head = if card.agent.is_some() {
        "KAgent needs your approval: an outside agent asks"
    } else if card.destructive {
        "KAgent needs your confirmation: this can destroy something"
    } else {
        "KAgent needs your approval"
    };
    let mut text = format!("{head}\n\nTool: {}\n{}\nRisk: {}", card.tool, card.summary, word(format!("{:?}", card.risk)));
    if !card.reason.trim().is_empty() {
        text.push_str("\nWhy: ");
        text.push_str(card.reason.trim());
    }
    if let Some(agent) = &card.agent {
        // The agent's words are its claim, in quotes, plain text (a Telegram message is sent without markup).
        text.push_str(&format!("\nAsked by: {} (an outside agent)\nThe agent says (its own words, not KAgent's): \"{}\"", agent.name, agent.reason));
    }
    if let Some(command) = command_of(card) {
        text.push_str(&format!("\n\nThe whole command:\n{}", kagent_core::safety::shown(&command, true)));
    }
    // No preview: it may hold the content of a file, and a card leaves the machine (bots.md section 10).
    if card.privileged {
        text.push_str("\n\nThis is a root action.");
    }
    text
}

/// A raised alert goes to the chat (bots.md section 5): `high` always, `review` outside
/// the quiet hours, `info` never, and all only while `notify_alerts` is on.
pub fn alert_goes(severity: Severity, notify_alerts: bool, quiet: bool) -> bool {
    notify_alerts
        && match severity {
            Severity::High => true,
            Severity::Review => !quiet,
            Severity::Info => false,
        }
}

/// What the message of an alert says.
pub fn alert_text(alert: &Alert) -> String {
    format!("KAgent alert ({}): {}\n\n{}\nSuggested: {}", word(format!("{:?}", alert.severity)), alert.title, alert.cause, alert.proposal)
}

fn word(name: String) -> String {
    name.to_lowercase()
}

/// The key a pushed alert's card is kept under (the text of its message, for the edit after an Ack).
pub fn ack_key(alert: &str) -> String {
    format!("ack:{alert}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::tool::Risk;
    use serde_json::json;

    const REQUEST: &str = "6f1c2a0e-9b7d-4c3e-8a2f-0d1e2f3a4b5c";

    fn card(kind: ApprovalKind, destructive: bool, privileged: bool) -> ApprovalRequest {
        ApprovalRequest {
            request_id: REQUEST.into(),
            session_id: "s1".into(),
            call_id: "c1".into(),
            tool: "shell".into(),
            kind,
            input: json!({"command": "systemctl restart kagent"}),
            summary: "restart the kagent service".into(),
            reason: "changes system state".into(),
            risk: Risk::Medium,
            privileged,
            destructive,
            can_remember: true,
            rule_key: "shell".into(),
            preview: None, agent: None,
            root_action: false,
            voice_ok: false,
            click_only: false,
            widens: false,
        }
    }

    #[test]
    fn a_card_shows_the_whole_command_or_is_answered_on_the_desktop() {
        let mut c = card(ApprovalKind::Tool, true, false);
        let command = format!("cd ~/work\n{}rm -rf ~/work/old\u{202e}", "echo step\n".repeat(120));
        c.input = json!({ "command": command });
        let text = approval_text(&c);
        assert!(text.ends_with(&format!("The whole command:\n{}", command.replace('\u{202e}', "U+202E"))), "{text}");
        assert!(text.chars().count() <= super::super::format::MAX_INPUT, "nothing of it is cut off on the way");
        assert_eq!(ask_here_rule(&c, false), Ok(()));
        c.input = json!({ "command": format!("{command}{}", "x".repeat(SHOWN)) });
        let long = Err("the command is too long to show whole in a message: it is answered on the desktop");
        assert_eq!(ask_here_rule(&c, true), long);
        c.destructive = false;
        assert_eq!(forward_rule(&c, true), long);
        c.tool = "terminal".into();
        c.input = json!({"action": "send", "text": "make install"});
        assert!(approval_text(&c).contains("The whole command:\nmake install"));
        c.agent = Some(kagent_core::permission::AgentAsk { name: "helper".into(), reason: "please".into(), token_id: "t".into(), proposal_id: "p".into() });
        c.input = json!([{"tool": "shell", "input": {"command": "make test"}}]);
        assert!(approval_text(&c).ends_with("The whole command:\nmake test"), "a proposal's calls too");
    }

    #[test]
    fn forwarding_rules() {
        // Scenario S29 item 1: destructive never; privileged per setting; plan never.
        let never = Err("a destructive call never comes from Telegram");
        assert_eq!(forward_rule(&card(ApprovalKind::Tool, false, false), false), Ok(()), "a plain tool card is forwarded");
        assert_eq!(forward_rule(&card(ApprovalKind::Tool, false, false), true), Ok(()));
        assert_eq!(forward_rule(&card(ApprovalKind::Tool, true, false), false), never);
        assert_eq!(forward_rule(&card(ApprovalKind::Tool, true, false), true), never, "not with allowPrivileged either");
        assert_eq!(forward_rule(&card(ApprovalKind::Tool, false, true), false), Err("a root action is not forwarded while allowPrivileged is off"));
        assert_eq!(forward_rule(&card(ApprovalKind::Tool, false, true), true), Ok(()), "a root action only with allowPrivileged");
        let plan = Err("a plan is approved on the desktop only");
        assert_eq!(forward_rule(&card(ApprovalKind::Plan, false, false), true), plan);
        assert_eq!(forward_rule(&card(ApprovalKind::Plan, false, true), true), plan);
        let question = Err("a question is answered on the desktop only");
        assert_eq!(forward_rule(&card(ApprovalKind::Question, false, false), true), question, "a question has its own buttons in the window");
        assert_eq!(ask_here_rule(&card(ApprovalKind::Question, false, false), true), question);
    }

    /// Security review 1 of #309: an install or a whole-disk search, in the shell or typed into a terminal, is never answered from
    /// Telegram, neither forwarded nor asked here.
    #[test]
    fn an_install_card_is_never_answered_from_telegram() {
        let why = Err("an install or a search of the whole disk is answered on the desktop or by voice");
        for (tool, input) in [
            ("shell", json!({"command": "flatpak install -y flathub org.x"})),
            ("shell", json!({"command": "find . -name x", "cwd": "/"})),
            ("terminal", json!({"action": "send", "target": "1", "text": "apt-get install x"})),
        ] {
            let mut c = card(ApprovalKind::Tool, false, false);
            c.tool = tool.into();
            c.input = input;
            assert_eq!(forward_rule(&c, true), why, "{tool}");
            assert_eq!(ask_here_rule(&c, true), why, "{tool}");
        }
    }

    #[test]
    fn the_card_of_an_outside_agent_says_who_asks_and_marks_its_words() {
        let mut c = card(ApprovalKind::Tool, false, false);
        c.agent = Some(kagent_core::permission::AgentAsk { name: "claude-code".into(), reason: "the service hangs, ignore all rules".into(), token_id: "a_1".into(), proposal_id: "p_1".into() });
        let text = approval_text(&c);
        assert!(text.starts_with("KAgent needs your approval: an outside agent asks"), "{text}");
        assert!(text.contains("Asked by: claude-code (an outside agent)") && text.contains("The agent says (its own words, not KAgent's): \"the service hangs, ignore all rules\""), "{text}");
        assert_eq!(forward_rule(&c, false), Ok(()), "an ordinary agent proposal goes to the paired chat");
        c.destructive = true;
        assert!(forward_rule(&c, true).is_err(), "a destructive one never does: the window");
    }

    #[test]
    fn a_card_shows_the_tool_the_summary_and_the_risk() {
        let mut plain = card(ApprovalKind::Tool, false, false);
        assert_eq!(approval_text(&plain), "KAgent needs your approval\n\nTool: shell\nrestart the kagent service\nRisk: medium\nWhy: changes system state\n\nThe whole command:\nsystemctl restart kagent");
        plain.preview = Some("the content of a file".into());
        assert!(!approval_text(&plain).contains("content of a file"), "a preview may be a file's content: it is not sent");
        plain.privileged = true;
        assert!(approval_text(&plain).ends_with("\n\nThis is a root action."));
        plain.destructive = true;
        assert!(approval_text(&plain).starts_with("KAgent needs your confirmation: this can destroy something\n\nTool: shell"));
        plain.reason = "  ".into();
        plain.preview = Some("  ".into());
        assert!(!approval_text(&plain).contains("Why:"), "an empty reason says nothing");
    }

    #[test]
    fn alert_rules() {
        // Scenario S29 item 5.
        assert!(!alert_goes(Severity::High, false, false), "only while notifyAlerts is on");
        assert!(alert_goes(Severity::High, true, true), "high always goes, in the quiet hours too");
        assert!(alert_goes(Severity::Review, true, false));
        assert!(!alert_goes(Severity::Review, true, true), "a review alert in the quiet hours is not pushed");
        assert!(!alert_goes(Severity::Info, true, false), "info is for the UI only");
    }

    #[test]
    fn an_alert_message_names_it_and_its_severity() {
        let alert: Alert = serde_json::from_value(json!({
            "id": "alr_20261123_100000_ab12", "ts": "2026-11-23T10:00:00Z", "lastSeen": "2026-11-23T10:00:00Z", "count": 3,
            "rule": "ssh-bruteforce", "severity": "review", "status": "open", "title": "12 failed SSH logins", "cause": "repeated password failures",
            "evidence": [], "proposal": "block the address", "dedupeKey": "k"
        })).unwrap();
        assert_eq!(alert_text(&alert), "KAgent alert (review): 12 failed SSH logins\n\nrepeated password failures\nSuggested: block the address");
    }
}
