//! Tests of the live brain, moved from brain.rs.

use super::*;
use kagent_core::protocol::Usage;

/// The review of 2026-12-17 (fault 2): the live model writes the `think` text, so it never answers a root or a rule's card with
/// it (it could approve its own action); the owner's own transcript does. Other cards it answers as before.
#[test]
fn think_never_answers_a_root_or_a_rule_card() {
    let card = kagent_core::permission::ApprovalRequest {
        request_id: "r".into(),
        session_id: "s".into(),
        call_id: "c".into(),
        tool: "package".into(),
        kind: Default::default(),
        input: serde_json::json!({}),
        summary: "upgrade 3 packages".into(),
        reason: String::new(),
        risk: kagent_core::tool::Risk::High,
        privileged: false,
        destructive: false,
        can_remember: false,
        rule_key: String::new(),
        preview: None,
        agent: None,
        root_action: false,
        voice_ok: true,
        click_only: false,
        widens: false,
    };
    assert!(think_may_answer(&card), "a plain card");
    assert!(!think_may_answer(&kagent_core::permission::ApprovalRequest { root_action: true, ..card.clone() }), "a root card");
    assert!(!think_may_answer(&kagent_core::permission::ApprovalRequest { click_only: true, ..card.clone() }), "a rule's card");
}

/// agent-loop.md D.1: the live model keeps its own fixed set; `tool_search` is for the chat model.
#[test]
fn tool_search_is_not_offered_to_the_live_model() {
    let spec = |name: &str| ToolSpec { name: name.into(), description: "d".into(), input_schema: serde_json::json!({"type": "object"}) };
    let advertised = vec![spec("todo_write"), spec("tool_search"), spec("settings")];
    for mode in [VoiceBrain::Live, VoiceBrain::Auto] {
        let tools = select_tools(advertised.clone(), mode, &["agent".to_string()]);
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert!(names.contains(&"todo_write") && !names.contains(&"tool_search"), "{mode:?}: {names:?}");
    }
}

/// factory.md section 4.1: no group declares an orchestration tool to the live model.
#[test]
fn the_live_model_is_declared_no_orchestration_tool_whatever_the_groups() {
    let spec = |name: &str| ToolSpec { name: name.into(), description: "d".into(), input_schema: serde_json::json!({"type": "object"}) };
    let names = ["agent_run", "coder_run", "workflow_run", "flow_run", "workflow_message", "plan_enter", "plan_exit", "agent_stop", "tickets", "settings"];
    let groups: Vec<String> = ["agent", "coders", "desktop", "tasks", "system"].map(String::from).to_vec();
    for mode in [VoiceBrain::Live, VoiceBrain::Auto] {
        let tools = select_tools(names.iter().map(|n| spec(n)).collect(), mode, &groups);
        let got: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert!(got.iter().all(|n| !kagent_core::permission::voice_work::is_orchestration(n)), "{mode:?}: {got:?}");
        assert!(got.contains(&"agent_stop") && got.contains(&"tickets"), "a direct command and the notes stay: {got:?}");
    }
}

fn card(summary: &str, strong: bool) -> Card {
    Card { strong, summary: summary.into(), full: false, about: String::new() }
}

/// voice.md section 10: the `classify_think` table.
#[test]
fn classify_think_table() {
    let cards = [card("reboot now", true), card("send the message", false)];
    let empty: [Card; 0] = [];
    for (text, pending, think) in [
        ("", &empty[..], Think::Brain),
        ("stop", &empty[..], Think::Stop),
        ("Stop that!", &empty[..], Think::Stop),
        ("ustavi", &empty[..], Think::Stop),
        ("stop the music", &empty[..], Think::Brain),
        ("what is my CPU temperature", &empty[..], Think::Brain),
        ("stop", &cards[..], Think::Handled),
        ("Yes, reboot.", &cards[..], Think::Handled),
        ("no", &cards[..], Think::Handled),
        ("stop the music", &cards[..], Think::Handled),
        ("what is my CPU temperature", &cards[..], Think::Brain),
    ] {
        assert_eq!(classify_think(text, pending, &empty), think, "{text:?} with {} waiting cards", pending.len());
    }
    // The same words that just answered a card from the transcript are that answer once...
    assert_eq!(classify_think("yes", &empty, &[card("send the message", false)]), Think::Handled);
    // ...but words that ask for more go to the brain, and so does "stop".
    assert_eq!(classify_think("yes, and then open Firefox", &empty, &[card("send the message", false)]), Think::Brain);
    assert_eq!(classify_think("stop", &empty, &[card("send the message", false)]), Think::Stop);
    assert_eq!(classify_think("what is the weather", &empty, &[card("send the message", false)]), Think::Brain);
}

#[test]
fn a_brain_turn_becomes_a_speakable_reply() {
    let result = |status, text: &str, error: Option<&str>| TurnResult { status, error: error.map(String::from), text: text.into(), usage: Usage::default() };
    assert_eq!(outcome(&result(TurnStatus::Completed, "**It is 45 C** on `coretemp`.", None)), ("It is 45 C on coretemp.".to_string(), OK));
    assert_eq!(outcome(&result(TurnStatus::Cancelled, "part", None)), (String::new(), CANCELLED));
    assert_eq!(outcome(&result(TurnStatus::Failed, "", Some("provider error 401"))), ("Sorry, I could not think: provider error 401".to_string(), FAILED));
    assert_eq!(outcome(&result(TurnStatus::Completed, "", None)), ("Sorry, I could not think: the brain gave no answer".to_string(), FAILED), "a turn with no text is not silence");
    assert_eq!(outcome(&result(TurnStatus::Failed, "", None)).1, FAILED);
    // The request limit (context.md section 5): the model's own words at the limit (a voice turn's text holds no account), then one
    // short line, not the account and not "could not think"; only the line when the model said nothing.
    let limit = result(TurnStatus::Failed, "**Let me** check one more file.", Some("stopped after 40 model requests (max iterations)"));
    assert_eq!(outcome(&limit), ("Let me check one more file. Stopped at the request limit of 40 model requests; what was done and what is open is in the conversation.".to_string(), FAILED));
    let limit = result(TurnStatus::Failed, "", Some("stopped after 40 model requests (max iterations)"));
    assert_eq!(outcome(&limit), ("Stopped at the request limit of 40 model requests; what was done and what is open is in the conversation.".to_string(), FAILED));
    assert_eq!(failed_line("stopped after 40 model requests (max iterations)"), "Stopped at the request limit of 40 model requests; what was done and what is open is in the conversation.");
    assert_eq!(failed_line("provider error 401"), "Sorry, I could not think: provider error 401");
}

#[test]
fn a_queued_call_takes_the_turn_over() {
    let calls = Calls::default();
    let (a, b) = (calls.start_think("a"), calls.start_think("b"));
    calls.start_tool("t".into(), CancellationToken::new());
    assert!(!a.taken_over.load(Ordering::Relaxed));
    calls.take_over("b");
    assert!(a.taken_over.load(Ordering::Relaxed) && !b.taken_over.load(Ordering::Relaxed), "the calls that waited for the turn give its reply to the queued one");
    assert!(!a.by_server.load(Ordering::Relaxed), "taking over is not a cancellation by the server");
    calls.finish("a");
    assert!(!calls.declared("think"));
    calls.declare(&[protocol::think_spec()]);
    assert!(calls.declared("think") && !calls.declared("system_info"));
}

/// context.md section 10: the live model is declared none of the tools its conversation leaves out, whatever group or name hides them.
#[tokio::test]
async fn what_the_conversation_leaves_out_is_not_declared_to_the_live_model() {
    let dir = tempfile::tempdir().unwrap();
    let (agent, session) = crate::tool_catalog::tests::agent_over(crate::tool_catalog::full_registry(dir.path()), dir.path(), kagent_core::agent::declare::Declare::All).await;
    let groups = ["desktop", "tasks", "system"].map(String::from);
    let names = |tools: Vec<ToolSpec>| tools.into_iter().map(|t| t.name).collect::<Vec<_>>();
    let before = names(tools(&agent, &session, VoiceBrain::Live, &groups).await);
    // Three of them are declared whatever the groups hold.
    for name in ["screen", "settings", "tasks", "system_info", "terminal"] {
        assert!(before.iter().any(|n| n == name), "{name}: {before:?}");
    }
    let off = kagent_core::session::context_off::ContextOff { tool_groups: vec!["tasks".into()], tools: vec!["screen".into(), "settings".into(), "terminal".into()], ..Default::default() };
    agent.set_context_off(&session, &off).await.unwrap();
    let after = names(tools(&agent, &session, VoiceBrain::Live, &groups).await);
    assert!(!after.iter().any(|n| off.hides_tool(n)), "{after:?}");
    assert_eq!(after, before.into_iter().filter(|n| !off.hides_tool(n)).collect::<Vec<_>>(), "and everything else is");
    // Only what is declared is recorded as declared.
    let calls = Calls::default();
    calls.declare(&tools(&agent, &session, VoiceBrain::Auto, &groups).await);
    assert!(calls.declared("system_info") && calls.declared("think") && !calls.declared("screen"));
}
