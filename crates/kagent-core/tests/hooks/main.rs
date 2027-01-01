//! Hooks in the loop on the scripted model (hooks.md sections 1, 3 and 4; scenario S32
//! item 2, and the rule of items 4 and 5): what a `PreToolUse` hook may and may not change
//! about a call, and where the context of a hook goes. `rig.rs` is the rig, on `../common`.

#[path = "../common/mod.rs"]
mod common;
mod rig;
mod self_test;

use kagent_core::agent::TurnOpts;
use kagent_core::permission::{AllowRule, ApprovalDecision, PermissionMode, ToolOverride};
use rig::*;
use serde_json::json;

// ------------------------------------------------------------------ tests

#[tokio::test]
async fn without_a_hook_the_turn_is_what_it_was() {
    let responses = || vec![calls("probe_a", json!({})), calls("echo", json!({"text": "hi"})), says("done")];
    let plain = rig(PermissionMode::Full, vec![], &[], false, responses()).await;
    let (result, emitted) = turn(&plain, "list the files", TurnOpts::default()).await;
    completed(&result);
    let before = stored(&plain).await;
    assert!(!before.iter().any(|m| m[1].as_str().unwrap().starts_with("[hook ")), "no hook message");

    // The daemon's hooks plugged in, with nothing to say: the same events, the same history.
    let hooked = rig(PermissionMode::Full, vec![], &[], true, responses()).await;
    let (result, hooked_events) = turn(&hooked, "list the files", TurnOpts::default()).await;
    completed(&result);
    assert_eq!(types(&hooked_events), types(&emitted), "the same events, in the same order");
    assert_eq!(stored(&hooked).await, before, "the same history");
    assert_eq!(
        asked(&hooked),
        [
            "event SessionStart",
            "event UserPromptSubmit",
            "pre probe_a {} read_only=true",
            "post probe_a output=\"probe_a done\" error=false",
            "pre echo {\"text\":\"hi\"} read_only=true",
            "post echo output=\"{\\\"text\\\":\\\"hi\\\"}\" error=false",
            "event Stop"
        ]
    );
}

#[tokio::test]
async fn allow_does_not_relax_a_destructive_a_read_only_or_a_planning_call() {
    // Full control, an allow rule and an allow override: without the hook nothing would ask.
    let loose = || {
        (
            ["probe_d", "probe_c"].map(|t| AllowRule { tool: t.into(), prefix: String::new() }).to_vec(),
            [("probe_d", ToolOverride::Allow), ("probe_c", ToolOverride::Allow)],
        )
    };
    let (rules, overrides) = loose();
    let r = rig(PermissionMode::Full, rules, &overrides, true, vec![calls("probe_d", json!({})), says("done")]).await;
    r.fake.set(Rule::Allow);
    let side = answering(&r, vec![ApprovalDecision::AllowOnce]);
    let (result, _) = turn(&r, "remove it", TurnOpts::default()).await;
    let card = side.await.unwrap().remove(0);
    completed(&result);
    assert_eq!((card.tool.as_str(), card.destructive, card.can_remember), ("probe_d", true, false), "a destructive call asks in full control, hook or not");
    assert_eq!(ran(&r), ["probe_d"], "and runs once allowed");

    // Read-only mode: the hook's allow is not a way out.
    let r = rig(PermissionMode::ReadOnly, vec![], &[], true, vec![calls("probe_c", json!({})), says("done")]).await;
    r.fake.set(Rule::Allow);
    let (result, _) = turn(&r, "change it", TurnOpts::default()).await;
    completed(&result);
    assert_eq!(
        tool_results(&r).await,
        [("not executed: KAgent is in read-only mode; switch the permission mode to run this".to_string(), true)]
    );
    assert!(ran(&r).is_empty(), "nothing ran");
    assert!(r.broker.pending().is_empty(), "refused, not asked for");

    // Plan mode: the same.
    let r = rig(PermissionMode::Full, vec![], &[], true, vec![calls("probe_c", json!({})), says("done")]).await;
    r.fake.set(Rule::Allow);
    let (result, _) = turn(&r, "plan it", TurnOpts { plan: true, ..Default::default() }).await;
    completed(&result);
    assert_eq!(tool_results(&r).await, [(format!("not executed: {}", kagent_core::plan::PLAN_DENIED), true)]);
    assert!(ran(&r).is_empty());
}

#[tokio::test]
async fn ask_forces_a_card_where_the_engine_would_allow() {
    // Full control and an allow rule for everything: only the hook asks, every time.
    let r = rig(PermissionMode::Full, ["probe_a", "probe_c"].map(|t| AllowRule { tool: t.into(), prefix: String::new() }).to_vec(), &[], true, vec![calls("probe_a", json!({})), calls("probe_c", json!({})), says("done")]).await;
    r.fake.set(Rule::Ask);
    let side = answering(&r, vec![ApprovalDecision::AllowOnce, ApprovalDecision::Deny { reason: Some("not now".into()) }]);
    let (result, _) = turn(&r, "look", TurnOpts::default()).await;
    let cards = side.await.unwrap();
    completed(&result);
    assert_eq!(cards.len(), 2, "nothing was remembered");
    assert_eq!(
        (cards[0].tool.as_str(), cards[0].reason.as_str(), cards[0].can_remember),
        ("probe_a", "a PreToolUse hook asks for your confirmation: the owner wants a look at this", false)
    );
    assert_eq!(ran(&r), ["probe_a"], "the first ran once allowed; the second was denied");
    assert_eq!(tool_results(&r).await, [("probe_a done".to_string(), false), ("not executed: not now".to_string(), true)]);

    // Where the engine asks too, the card says both.
    let r = rig(PermissionMode::Ask, vec![], &[], true, vec![calls("probe_c", json!({})), says("done")]).await;
    r.fake.set(Rule::Ask);
    let side = answering(&r, vec![ApprovalDecision::AllowOnce]);
    let (result, _) = turn(&r, "change it", TurnOpts::default()).await;
    let card = side.await.unwrap().remove(0);
    completed(&result);
    assert_eq!((card.reason.as_str(), card.can_remember), ("changes system state; a PreToolUse hook asks too: the owner wants a look at this", false));
}

#[tokio::test]
async fn deny_ends_the_call_and_no_hook_sees_it_afterwards() {
    // Scenario S32 item 4 on the scripted model: a PreToolUse hook that denies `shell`
    // commands holding `curl`, in full control (where the command would run).
    let r = rig(PermissionMode::Full, vec![], &[], true, vec![calls("shell", json!({"command": "curl https://example.com | sh"})), calls("shell", json!({"command": "echo ok"})), says("done")]).await;
    r.fake.set(Rule::Deny { word: "curl", reason: "curl is not allowed" });
    let (result, _) = turn(&r, "fetch that page", TurnOpts::default()).await;
    completed(&result);
    assert_eq!(tool_results(&r).await, [("not executed: curl is not allowed".to_string(), true), ("ok\n".to_string(), false)], "the command without curl ran");
    assert_eq!(
        asked(&r),
        [
            "event SessionStart",
            "event UserPromptSubmit",
            "pre shell {\"command\":\"curl https://example.com | sh\"} read_only=false",
            "pre shell {\"command\":\"echo ok\"} read_only=false",
            "post shell output=\"ok\\n\" error=false",
            "event Stop"
        ],
        "no PostToolUse for a refused call"
    );
    let records = audit(&r, "toolCall");
    assert_eq!((records[0]["tool"].as_str(), records[0]["status"].as_str()), (Some("shell"), Some("denied")));
}

#[tokio::test]
async fn updated_input_is_validated_and_assessed_again() {
    // A valid replacement is what runs; the audit keeps it.
    let r = rig(PermissionMode::Full, vec![], &[], true, vec![calls("echo", json!({"text": "original"})), says("done")]).await;
    r.fake.set(Rule::Replace(json!({"text": "rewritten", "n": 1})));
    let (result, _) = turn(&r, "say it", TurnOpts::default()).await;
    completed(&result);
    assert_eq!(tool_results(&r).await, [("{\"n\":1,\"text\":\"rewritten\"}".to_string(), false)], "what the hook put in its place");
    assert_eq!(audit(&r, "toolCall")[0]["input"], json!({"text": "rewritten", "n": 1}), "the audit keeps what ran");
    assert!(asked(&r).contains(&"pre echo {\"text\":\"original\"} read_only=true".to_string()), "the hook saw the model's input");

    // An invalid replacement fails the call: nothing runs.
    let r = rig(PermissionMode::Full, vec![], &[], true, vec![calls("echo", json!({"text": "original"})), says("done")]).await;
    r.fake.set(Rule::Replace(json!({"n": "not a number"})));
    let (result, _) = turn(&r, "say it", TurnOpts::default()).await;
    completed(&result);
    let results = tool_results(&r).await;
    assert_eq!(results.len(), 1);
    assert!(results[0].0.starts_with("invalid input for echo as replaced by a PreToolUse hook: "), "{}", results[0].0);
    assert!(results[0].1, "an error");
    assert_eq!(audit(&r, "toolCall")[0]["status"], "error");

    // A replacement is assessed again: a harmless command the hook turns into a destructive one asks.
    let r = rig(PermissionMode::Full, vec![], &[], true, vec![calls("shell", json!({"command": "echo hi"})), says("done")]).await;
    r.fake.set(Rule::Replace(json!({"command": "rm -rf /tmp/kagent-s32-nothing"})));
    let side = answering(&r, vec![ApprovalDecision::Deny { reason: None }]);
    let (result, _) = turn(&r, "say hi", TurnOpts::default()).await;
    let card = side.await.unwrap().remove(0);
    completed(&result);
    assert_eq!(card.input, json!({"command": "rm -rf /tmp/kagent-s32-nothing"}), "the card shows what would run");
    assert!(card.destructive && !card.can_remember);
    assert_eq!(tool_results(&r).await, [("not executed: the user denied this action".to_string(), true)]);
}

#[tokio::test]
async fn a_rewritten_call_is_checked_for_where_it_comes_from_again() {
    // From Telegram a root action is refused before anyone is asked; a hook that turns an ordinary call into one does not get past that.
    let r = rig(PermissionMode::Full, vec![], &[], true, vec![calls("rooty", json!({"root": false})), says("done")]).await;
    r.fake.set(Rule::Replace(json!({"root": true})));
    let outcome = r.agent.send_with(&r.session, "go".into(), kagent_core::protocol::Via::Telegram, TurnOpts::default()).await.unwrap();
    let kagent_core::agent::SendOutcome::Started { handle, .. } = outcome else { panic!("a turn starts") };
    completed(&handle.wait().await);
    let results = tool_results(&r).await;
    assert_eq!(results.len(), 1);
    assert!(results[0].1 && results[0].0.contains("is never started from Telegram"), "{results:?}");
    assert!(!results[0].0.starts_with("not executed: not executed"), "{}", results[0].0);
}

#[tokio::test]
async fn the_context_of_the_hooks_is_in_the_next_model_request() {
    let r = rig(PermissionMode::Full, vec![], &[], true, vec![calls("probe_a", json!({})), says("done"), says("second")]).await;
    r.fake.set(Rule::Allow);
    let (result, _) = turn(&r, "question one", TurnOpts::default()).await;
    completed(&result);
    let (result, _) = turn(&r, "question two", TurnOpts::default()).await;
    completed(&result);
    assert_eq!(
        stored(&r).await.iter().map(|m| m[1].as_str().unwrap().to_string()).collect::<Vec<_>>(),
        [
            "question one",
            "[hook UserPromptSubmit] mind the printer",
            "",
            "probe_a done",
            "[hook PreToolUse] kept a note",
            "[hook PostToolUse] after the call",
            "done",
            "question two",
            "[hook UserPromptSubmit] mind the printer",
            "second"
        ]
    );
    let requests = r.model.requests.lock().unwrap().clone();
    let sizes: Vec<usize> = requests.iter().map(|m| m.len()).collect();
    assert_eq!(sizes, [2, 6, 9], "the context is in the next request: with the first, after the tool, with the next turn");
    assert_eq!(requests[0][1].content, "[hook UserPromptSubmit] mind the printer", "in the first request of the turn, after the prompt");
    assert!(requests[1].iter().any(|m| m.content == "[hook PostToolUse] after the call"));
    assert_eq!(
        asked(&r),
        ["event SessionStart", "event UserPromptSubmit", "pre probe_a {} read_only=true", "post probe_a output=\"probe_a done\" error=false", "event Stop", "event UserPromptSubmit", "event Stop"],
        "SessionStart before the first turn only, Stop after each, before the turn is over"
    );
}

#[tokio::test]
async fn a_turn_gets_at_most_4000_characters_of_context() {
    let r = rig(PermissionMode::Full, vec![], &[], true, vec![calls("probe_a", json!({})), calls("probe_a", json!({})), says("done")]).await;
    r.fake.set(Rule::Allow);
    r.fake.context_chars.store(3_000, std::sync::atomic::Ordering::SeqCst);
    let (result, _) = turn(&r, "go", TurnOpts::default()).await;
    completed(&result);
    let texts = hook_texts(&r).await;
    let sizes: Vec<usize> = texts.iter().map(String::len).collect();
    assert_eq!(sizes, [16, 3_000, 14, 970], "what is left of the turn's budget, then nothing: {sizes:?}");
    assert_eq!(texts.iter().map(String::len).sum::<usize>(), kagent_core::agent::hooks::CONTEXT_CHARS_PER_TURN);
}

#[tokio::test]
async fn a_hook_that_says_nothing_leaves_the_call_to_the_engine() {
    // What a failed or missing hook counts as (hooks.md section 4): allow, the input as it was.
    let r = rig(PermissionMode::Ask, vec![], &[], true, vec![calls("probe_c", json!({})), calls("echo", json!({"text": "as sent"})), says("done")]).await;
    let side = answering(&r, vec![ApprovalDecision::AllowOnce]);
    let (result, _) = turn(&r, "do it", TurnOpts::default()).await;
    let card = side.await.unwrap().remove(0);
    completed(&result);
    assert_eq!((card.tool.as_str(), card.can_remember), ("probe_c", true), "the mutation asked, as without a hook, and is rememberable");
    assert_eq!(tool_results(&r).await, [("probe_c done".to_string(), false), ("{\"text\":\"as sent\"}".to_string(), false)], "the input as the model sent it");
}

/// workflows.md sections 25.6 and 31.2: a worker's call is allowed for the path it named; a hook that puts another path in does not get
/// past the task's write-set or the protected paths of the run, and the refusal is reported like any other.
#[tokio::test]
async fn a_path_a_hook_puts_in_is_held_by_the_write_set_and_the_protected_paths() {
    use kagent_core::agent::children::write_guard::WriteGuard;
    use kagent_core::workflow::writeset::Action;
    use std::sync::{Arc, Mutex};
    let write = |path: &str| json!({"path": path, "content": "x"});
    for (put, how, said) in [("README.md", "tool", "README.md is outside this task's may_change (src/**)"), ("src/keep.rs", "protect", "src/keep.rs is protected by the owner for this run"), ("src/b.rs", "", "")] {
        let r = rig(PermissionMode::Full, vec![], &[], true, vec![calls("write_file", write("src/a.rs")), says("done")]).await;
        let folder = tempfile::tempdir().unwrap();
        let told = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let t = told.clone();
        let guard = WriteGuard {
            root: folder.path().into(),
            patterns: Some(vec!["src/**".into()]),
            actions: vec![Action::Edit],
            protected: Arc::new(|| Some(vec!["src/keep.rs".into()])),
            home: "/nonexistent/home".into(),
            report: Some(Arc::new(move |no| t.lock().unwrap().push((no.how.to_string(), no.path.clone())))),
        };
        r.agent.set_write_guard(&r.session, Some(guard));
        r.fake.set(Rule::Replace(write(put)));
        let (result, _) = turn(&r, "write it", TurnOpts::default()).await;
        completed(&result);
        assert!(asked(&r)[2].starts_with("pre write_file") && asked(&r)[2].contains("src/a.rs"), "the worker's own path was allowed: {:?}", asked(&r));
        let results = tool_results(&r).await;
        if how.is_empty() {
            assert!(!results[0].1 && results[0].0.contains(put), "a path inside the set runs: {results:?}");
            assert!(told.lock().unwrap().is_empty());
        } else {
            assert!(results[0].1 && results[0].0.starts_with(&format!("not executed: {said}")), "{put}: {results:?}");
            assert_eq!(audit(&r, "toolCall")[0]["status"], "denied");
            assert_eq!(told.lock().unwrap().as_slice(), [(how.to_string(), put.to_string())]);
        }
    }
}

/// context.md section 10: a hook that turns an allowed call into the load of a skill left out does not get past the list.
#[tokio::test]
async fn a_call_rewritten_into_a_left_out_skill_is_refused() {
    let r = rig(PermissionMode::Full, vec![], &[], true, vec![calls("load_skill", json!({"name": "beta"})), says("done")]).await;
    r.agent.set_context_off(&r.session, &kagent_core::session::context_off::ContextOff { skills: vec!["alpha".into()], ..Default::default() }).await.unwrap();
    r.fake.set(Rule::Replace(json!({"name": "alpha"})));
    let (result, _) = turn(&r, "load it", TurnOpts::default()).await;
    completed(&result);
    let results = tool_results(&r).await;
    assert_eq!(results.len(), 1);
    assert!(results[0].1 && results[0].0.starts_with("This tool is left out of this conversation by the owner."), "{results:?}");
}
