//! The answers of `approve.rs`: the words, stop phrases, cards and question cards.

use super::*;

#[test]
fn answers() {
    assert_eq!(classify("Yes.", false), Some(Answer::Yes));
    assert_eq!(classify("go ahead", false), Some(Answer::Yes));
    assert_eq!(classify("Ja, lahko.", false), Some(Answer::Yes));
    assert_eq!(classify("No, don't send it", false), Some(Answer::No));
    assert_eq!(classify("wait", false), Some(Answer::No));
    assert_eq!(classify("prosecco", false), None);
    assert_eq!(classify("ok now write to Miha that I will be late for the meeting today", false), None, "a new request, not an answer");
    assert_eq!(classify("yes", true), None, "root needs an explicit approve");
    assert_eq!(classify("I approve", true), Some(Answer::Yes));
    for said in ["Confirmed.", "Potrjujem.", "Da, potrdi.", "potrjeno"] {
        assert_eq!(classify(said, true), Some(Answer::Yes), "{said}: a word of the closed list");
    }
    for said in ["Yes.", "Go ahead.", "Allora.", "upgrade", "da"] {
        assert_eq!(classify(said, true), None, "{said}: not a root confirmation");
    }
    // Destructive: the transcript that rebooted the PC must not confirm anything.
    assert_eq!(classify_for("Should we reboot?", true, "reboot now"), None);
    assert_eq!(classify_for("Ezel", true, "reboot now"), None);
    assert_eq!(classify_for("b", true, "reboot now"), None);
    assert_eq!(classify_for("yes", true, "reboot now"), None, "a bare yes is not enough");
    assert_eq!(classify_for("Yes, reboot.", true, "reboot now"), Some(Answer::Yes));
    assert_eq!(classify_for("confirm", true, "reboot now"), Some(Answer::Yes));
    assert_eq!(classify_for("no, don't reboot", true, "reboot now"), Some(Answer::No));
}

/// voice.md section 10: the `is_stop` table.
#[test]
fn stop_phrases() {
    for said in ["stop", "Stop.", "cancel", "ustavi", "prekliči", "pozabi", "stop that", "cancel that", "never mind", "Stop that!", "ustavi, prekliči"] {
        assert!(is_stop(said), "{said} is only a stop phrase");
    }
    for said in ["", "...", "stop the music", "stop it", "cancel the reboot", "can you stop the music", "never", "that", "please stop the printer job", "stoppodal"] {
        assert!(!is_stop(said), "{said} is a request");
    }
    // "Stop" is also a "no" to a waiting card: the card comes first (classify_think).
    let agent_card = kagent_core::permission::ApprovalRequest {
        request_id: "r".into(),
        session_id: "agent:a_1".into(),
        call_id: "c".into(),
        tool: "systemd".into(),
        kind: Default::default(),
        input: json!([]),
        summary: "Agent claude-code asks: restart nginx".into(),
        reason: String::new(),
        risk: kagent_core::tool::Risk::Medium,
        privileged: false,
        destructive: false,
        can_remember: false,
        rule_key: String::new(),
        preview: None,
        agent: Some(kagent_core::permission::AgentAsk { name: "claude-code".into(), reason: "x".into(), token_id: String::new(), proposal_id: String::new() }),
        root_action: false,
        voice_ok: false,
        click_only: false,
        widens: false,
    };
    // A card of another origin is answered only once it was said, so a plain yes answers it; its summary is never the action word.
    assert!(!strong(&agent_card) && action_of(&agent_card).is_empty());
    let c = Card::of(&agent_card, false);
    assert!(c.answers("yes") && c.answers("ok go ahead") && c.answers("no") && c.answers("stop"));
    assert!(!c.answers("yes agent please restart the nginx service and then the database too"), "a long utterance is a new request");
    // A root action (priv-ops.md section 8): "yes" with the action's word does not answer it, only confirm/approve.
    let mut upgrade = agent_card.clone();
    upgrade.agent = None;
    upgrade.session_id = "s".into();
    upgrade.summary = "upgrade 2 packages (apt)".into();
    upgrade.privileged = true;
    upgrade.root_action = true;
    let c = Card::of(&upgrade, false);
    assert!(!c.answers("yes upgrade") && !c.answers("yes") && c.answers("confirm") && c.answers("approve"));
    let root = Card { strong: true, summary: String::new(), full: false, about: String::new() };
    assert!(!root.answers("yes") && root.answers("approve") && root.answers("confirm") && root.answers("no"), "root needs approve");
    let card = Card { strong: false, summary: "send the message".into(), full: false, about: String::new() };
    assert!(card.answers("stop the music") && card.answers("stop"));
    // In full (the owner's decision of 2026-12-16): a plain yes answers a root card, a not is a no, a question is no answer.
    let c = Card::of(&upgrade, true);
    assert!(c.answer("yes") == Some(Answer::Yes) && c.answer("go ahead") == Some(Answer::Yes) && c.answer("Proceed.") == Some(Answer::Yes));
    assert_eq!(c.answer("not now"), Some(Answer::No));
    assert_eq!(c.answer("should we upgrade?"), None);
}

/// network-guard.md section 13.4: a "not" anywhere makes a strong answer a no; a plain card keeps today's rules.
#[test]
fn a_not_in_a_strong_answer_is_a_no() {
    for said in ["please do not block it", "do not confirm", "confirm, no wait", "never confirm that", "hold on, confirm later", "ne potrdi", "nikar ne potrdi", "brez tega, potrdi"] {
        assert_ne!(classify_for(said, true, ""), Some(Answer::Yes), "{said}");
    }
    assert_eq!(classify_for("do not confirm", true, ""), Some(Answer::No));
    for said in ["confirm", "Confirm.", "approve", "potrdi", "confirm please", "yes, confirm"] {
        assert_eq!(classify_for(said, true, ""), Some(Answer::Yes), "{said}");
    }
    for said in ["yes", "ok", "go ahead", "yes, block it", "sure, do it"] {
        assert_eq!(classify_for(said, true, ""), None, "{said} is not a strong yes");
    }
    assert_eq!(classify_for("why not, yes", false, ""), Some(Answer::Yes), "a plain card is unchanged");
}

/// A guard card carded from voice is strong, and the transcript never answers it (only the repeated call does).
#[test]
fn a_guard_card_is_strong_and_not_answered_by_the_transcript() {
    let mut card = question_card(json!({}));
    card.kind = ApprovalKind::Tool;
    card.tool = "router_block_ip".into();
    card.summary = "block 203.0.113.9 at the router for 1 hour".into();
    card.root_action = true;
    card.voice_ok = true;
    assert!(strong(&card) && guard_card(&card) && action_of(&card).is_empty());
    card.root_action = false;
    assert!(!guard_card(&card), "from chat it is a plain card");
}

fn question_card(input: Value) -> ApprovalRequest {
    ApprovalRequest {
        request_id: "q".into(),
        session_id: "s".into(),
        call_id: "c".into(),
        tool: "ask_owner".into(),
        kind: ApprovalKind::Question,
        input,
        summary: "Ask owner".into(),
        reason: String::new(),
        risk: kagent_core::tool::Risk::Low,
        privileged: false,
        destructive: false,
        can_remember: false,
        rule_key: String::new(),
        preview: None,
        agent: None,
        root_action: false,
        voice_ok: false,
        click_only: false,
        widens: false,
    }
}

#[test]
fn a_question_card_is_answered_by_number_or_label() {
    let card = question_card(json!({"questions": [{"question": "Which engine type?", "header": "Engine type",
        "options": [{"label": "Hybrid"}, {"label": "Synthesis"}], "multiSelect": false}]}));
    assert_eq!(question_answer(&card, "the first"), Some("Hybrid".into()));
    assert_eq!(question_answer(&card, "two"), Some("Synthesis".into()));
    assert_eq!(question_answer(&card, "2"), Some("Synthesis".into()));
    assert_eq!(question_answer(&card, "hybrid please"), Some("Hybrid".into()));
    assert_eq!(question_answer(&card, "yes"), None, "a plain yes does not answer a question card");
    assert_eq!(question_answer(&card, "maybe later"), None);
    let multi = question_card(json!({"questions": [{"question": "Which?", "header": "Pick", "options": [{"label": "A"}, {"label": "B"}], "multiSelect": true}]}));
    assert_eq!(question_answer(&multi, "A"), None, "a multi-choice question is answered by click");
    let two = question_card(json!({"questions": [{"question": "a?", "header": "A", "options": [{"label": "x"}, {"label": "y"}]}, {"question": "b?", "header": "B", "options": [{"label": "m"}, {"label": "n"}]}]}));
    assert_eq!(question_answer(&two, "x"), None, "two questions are answered by click");
    let mut tool_card = question_card(json!({"questions": [{"question": "q", "header": "h", "options": [{"label": "a"}, {"label": "b"}]}]}));
    tool_card.kind = ApprovalKind::Tool;
    assert_eq!(question_answer(&tool_card, "a"), None, "only a question card");
}
