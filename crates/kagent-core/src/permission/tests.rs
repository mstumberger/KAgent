//! The unit tests of the permission engine and the broker.

use std::time::Duration;

use serde_json::Value;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::tool::Risk;

fn call(read_only: bool, needs_approval: bool, privileged: bool) -> CallAssessment {
    CallAssessment {
        read_only,
        needs_approval,
        always_ask: privileged,
        privileged,
        concurrency_safe: read_only,
        risk: Risk::Medium,
        summary: String::new(),
        rule_key: "systemctl restart nginx".into(),
        destructive: false,
        ask_first: false,
        research: false,
        remote_asks: false,
        ask_reason: None,
        root_action: false,
        unsayable: false,
        kagent_says: false,
        guard_action: false,
        full_asks: false,
        owner_only: false,
        attended_only: false,
        widens: false,
        danger: None,
        refuse: None,
        timeout_ms: None,
    }
}

#[test]
fn destructive_always_asks_even_with_full_control_and_rules() {
    let e = PermissionEngine::new(PermissionMode::Full, vec![AllowRule { tool: "system_power".into(), prefix: "".into() }]);
    let mut ovr = std::collections::HashMap::new();
    ovr.insert("system_power".to_string(), ToolOverride::Allow);
    e.set_overrides(ovr);
    let reboot = call(false, true, false).destructive("deletes files under /x");
    assert!(matches!(e.evaluate("s", "system_power", &reboot), Decision::Ask { .. }), "full control + allow rule + allow override still ask");
    e.set_mode(PermissionMode::ReadOnly);
    assert!(matches!(e.evaluate("s", "system_power", &reboot), Decision::Deny { .. }));
}

#[test]
fn modes_and_rules() {
    let e = PermissionEngine::new(PermissionMode::Ask, vec![]);
    assert!(matches!(e.evaluate("s", "systemd", &call(true, false, false)), Decision::Allow { .. }));
    assert!(matches!(e.evaluate("s", "systemd", &call(false, true, false)), Decision::Ask { .. }));
    e.add_rule(AllowRule { tool: "systemd".into(), prefix: "systemctl restart".into() });
    assert!(matches!(e.evaluate("s", "systemd", &call(false, true, false)), Decision::Allow { .. }));
    // Privileged calls ignore rules and trusted mode.
    e.set_mode(PermissionMode::Trusted);
    assert!(matches!(e.evaluate("s", "systemd", &call(false, true, true)), Decision::Ask { .. }));
    e.set_mode(PermissionMode::ReadOnly);
    assert!(matches!(e.evaluate("s", "systemd", &call(false, true, false)), Decision::Deny { .. }));
}

#[test]
fn session_rules_are_scoped_to_their_session() {
    // Scenario S17 item 3: "this session" allowed in A does not allow the call in B.
    let e = PermissionEngine::new(PermissionMode::Ask, vec![]);
    let mut shell_ls = call(false, true, false);
    shell_ls.rule_key = "shell ls".into();
    assert!(matches!(e.evaluate("A", "shell", &shell_ls), Decision::Ask { .. }));
    e.add_session_rule("A", AllowRule { tool: "shell".into(), prefix: "shell ls".into() });
    assert!(matches!(e.evaluate("A", "shell", &shell_ls), Decision::Allow { .. }), "still allowed in A");
    assert!(matches!(e.evaluate("B", "shell", &shell_ls), Decision::Ask { .. }), "session B still shows a card");
    assert!(matches!(e.evaluate("", "shell", &shell_ls), Decision::Ask { .. }), "no session id matches nothing");
    // The rule covers only its key prefix, as an "always allow" rule does.
    let mut shell_rm = call(false, true, false);
    shell_rm.rule_key = "shell rm -rf x".into();
    assert!(matches!(e.evaluate("A", "shell", &shell_rm), Decision::Ask { .. }));
}

#[test]
fn overrides() {
    let e = PermissionEngine::new(PermissionMode::Ask, vec![]);
    let mut o = std::collections::HashMap::new();
    o.insert("systemd".to_string(), ToolOverride::Deny);
    o.insert("journal".to_string(), ToolOverride::Ask);
    o.insert("shell".to_string(), ToolOverride::Allow);
    e.set_overrides(o);
    assert!(matches!(e.evaluate("s", "systemd", &call(true, false, false)), Decision::Deny { .. }));
    assert!(matches!(e.evaluate("s", "journal", &call(true, false, false)), Decision::Ask { .. }));
    assert!(matches!(e.evaluate("s", "shell", &call(false, true, false)), Decision::Allow { .. }));
    // allow never relaxes privileged calls, and read-only mode still wins.
    assert!(matches!(e.evaluate("s", "shell", &call(false, true, true)), Decision::Ask { .. }));
    e.set_mode(PermissionMode::ReadOnly);
    assert!(matches!(e.evaluate("s", "shell", &call(false, true, false)), Decision::Deny { .. }));
}

#[test]
fn a_call_of_an_outside_agent_asks_in_every_mode_and_no_rule_satisfies_it() {
    let ask = |e: &PermissionEngine, c: &CallAssessment| matches!(e.evaluate_from("mcp", "systemd", c, Origin::Agent), Decision::Ask { .. });
    let mutating = call(false, true, false);
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let e = PermissionEngine::new(mode, vec![]);
        assert!(ask(&e, &mutating), "{mode:?} without a rule");
        e.add_rule(AllowRule { tool: "systemd".into(), prefix: "systemctl restart".into() });
        e.add_session_rule("mcp", AllowRule { tool: "systemd".into(), prefix: "systemctl restart".into() });
        assert!(ask(&e, &mutating), "{mode:?} with a matching rule and a session allowance");
        e.set_overrides([("systemd".to_string(), ToolOverride::Allow)].into());
        assert!(ask(&e, &mutating), "{mode:?} with an override allow");
        // The chat of the same engine is as before.
        let chat = e.evaluate("mcp", "systemd", &mutating);
        assert!(matches!(chat, Decision::Allow { .. }), "{mode:?}: the chat is allowed by the rule");
        // A call that needs no approval is not read-only either: it asks too.
        assert!(ask(&e, &call(false, false, false)), "{mode:?}: not read-only, no approval needed");
        // Read-only calls run; a deny override and read-only mode still refuse.
        assert!(matches!(e.evaluate_from("mcp", "systemd", &call(true, false, false), Origin::Agent), Decision::Allow { .. }));
        e.set_overrides([("systemd".to_string(), ToolOverride::Deny)].into());
        assert!(matches!(e.evaluate_from("mcp", "systemd", &mutating, Origin::Agent), Decision::Deny { .. }));
    }
    let e = PermissionEngine::new(PermissionMode::ReadOnly, vec![]);
    assert!(matches!(e.evaluate_from("mcp", "systemd", &mutating, Origin::Agent), Decision::Deny { .. }));
}

#[tokio::test]
async fn broker_resolves_and_cancels() {
    let (tx, _rx) = broadcast::channel(16);
    let broker = PermissionBroker::new(tx, Duration::from_secs(5));
    let req = ApprovalRequest {
        request_id: "r1".into(),
        session_id: "s".into(),
        call_id: "c".into(),
        tool: "t".into(),
        kind: ApprovalKind::Tool,
        input: Value::Null,
        summary: String::new(),
        reason: String::new(),
        risk: Risk::Low,
        privileged: false,
        destructive: false,
        can_remember: true,
        rule_key: String::new(),
        preview: None, agent: None,
        root_action: false,
        voice_ok: false,
        click_only: false,
        widens: false,
    };
    let b2 = broker.clone();
    let waiter = tokio::spawn({
        let req = req.clone();
        async move { b2.request(req, &CancellationToken::new()).await }
    });
    while broker.pending().is_empty() {
        tokio::task::yield_now().await;
    }
    assert!(broker.resolve("r1", ApprovalDecision::AllowOnce, crate::permission::ApprovalVia::Click));
    assert_eq!(waiter.await.unwrap(), ApprovalDecision::AllowOnce);

    let cancel = CancellationToken::new();
    cancel.cancel();
    let d = broker.request(ApprovalRequest { request_id: "r2".into(), ..req.clone() }, &cancel).await;
    assert!(matches!(d, ApprovalDecision::Deny { .. }));

    // How each card was answered (config.md section 6, `via`).
    assert_eq!(broker.request_via(ApprovalRequest { request_id: "r3".into(), ..req.clone() }, &cancel).await.1, crate::permission::ApprovalVia::Cancel);
    let quick = PermissionBroker::new(broadcast::channel(8).0, Duration::from_millis(10));
    let (d, via) = quick.request_via(ApprovalRequest { request_id: "r4".into(), ..req.clone() }, &CancellationToken::new()).await;
    assert_eq!((d.label(), via.label()), ("deny", "timeout"));
    for via in [crate::permission::ApprovalVia::Voice, crate::permission::ApprovalVia::Telegram, crate::permission::ApprovalVia::Rule] {
        let b2 = broker.clone();
        let r = ApprovalRequest { request_id: format!("v-{}", via.label()), ..req.clone() };
        let waiter = tokio::spawn(async move { b2.request_via(r, &CancellationToken::new()).await });
        while broker.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        assert!(broker.resolve(&format!("v-{}", via.label()), ApprovalDecision::AllowOnce, via));
        assert_eq!(waiter.await.unwrap(), (ApprovalDecision::AllowOnce, via));
    }
}

#[test]
fn full_control_allows_everything_but_root() {
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    let mut always = call(false, true, false);
    always.always_ask = true;
    assert!(matches!(e.evaluate("s", "terminal", &always), Decision::Allow { .. }));
    assert!(matches!(e.evaluate("s", "package", &call(false, true, true)), Decision::Ask { .. }), "root still asks");
    let mut ovr = std::collections::HashMap::new();
    ovr.insert("shell".to_string(), ToolOverride::Deny);
    e.set_overrides(ovr);
    assert!(matches!(e.evaluate("s", "shell", &call(false, true, false)), Decision::Deny { .. }), "deny overrides win");
}

// ------------------------------------------------------------------ `ask_first` (coder_run: the tool sees the folder)

fn first(rule_key: &str) -> CallAssessment {
    CallAssessment { ask_first: true, rule_key: rule_key.into(), ..call(false, true, false) }
}

#[test]
fn a_call_that_asks_first_asks_once_per_conversation_in_every_mode_but_full_control() {
    let key = "coder_run claude-plan app";
    for mode in [PermissionMode::Ask, PermissionMode::Trusted] {
        let e = PermissionEngine::new(mode, vec![]);
        assert!(matches!(e.evaluate("s1", "coder_run", &first(key)), Decision::Ask { .. }), "{mode:?}: the first call asks");
        e.add_session_rule("s1", AllowRule { tool: "coder_run".into(), prefix: key.into() });
        assert!(matches!(e.evaluate("s1", "coder_run", &first(key)), Decision::Allow { .. }), "{mode:?}: the conversation's allowance covers the later calls");
        assert!(matches!(e.evaluate("s2", "coder_run", &first(key)), Decision::Ask { .. }), "{mode:?}: another conversation asks again");
        assert!(matches!(e.evaluate("s1", "coder_run", &first("coder_run claude-edit app")), Decision::Ask { .. }), "{mode:?}: another profile asks again");
    }
    let full = PermissionEngine::new(PermissionMode::Full, vec![]);
    assert!(matches!(full.evaluate("s1", "coder_run", &first(key)), Decision::Allow { .. }), "full control in the chat lets it through");
    assert!(matches!(PermissionEngine::new(PermissionMode::ReadOnly, vec![]).evaluate("s1", "coder_run", &first(key)), Decision::Deny { .. }));
}

#[test]
fn a_call_that_asks_first_always_asks_from_voice_and_from_an_outside_agent() {
    let key = "coder_run claude-plan app";
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let e = PermissionEngine::new(mode, vec![AllowRule { tool: "coder_run".into(), prefix: "coder_run".into() }]);
        e.add_session_rule("s1", AllowRule { tool: "coder_run".into(), prefix: key.into() });
        assert!(matches!(e.evaluate_from("s1", "coder_run", &first(key), Origin::Voice), Decision::Ask { .. }), "{mode:?}: voice asks, whatever was allowed");
        assert!(matches!(e.evaluate_from("s1", "coder_run", &first(key), Origin::Agent), Decision::Ask { .. }), "{mode:?}: an outside agent asks");
    }
}

#[test]
fn a_call_that_only_reads_asks_once_by_voice_and_the_conversation_covers_the_next() {
    let key = "coder_run claude-plan app";
    let plan = || CallAssessment { research: true, ..first(key) };
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        // A remembered rule is not this conversation's allowance: the first call by voice asks in every mode.
        let e = PermissionEngine::new(mode, vec![AllowRule { tool: "coder_run".into(), prefix: "coder_run".into() }]);
        assert!(matches!(e.evaluate_from("s1", "coder_run", &plan(), Origin::Voice), Decision::Ask { .. }), "{mode:?}: the first call asks");
        e.add_session_rule("s1", AllowRule { tool: "coder_run".into(), prefix: key.into() });
        assert!(matches!(e.evaluate_from("s1", "coder_run", &plan(), Origin::Voice), Decision::Allow { .. }), "{mode:?}: covered by the conversation");
        assert!(matches!(e.evaluate_from("s2", "coder_run", &plan(), Origin::Voice), Decision::Ask { .. }), "{mode:?}: another conversation asks");
        assert!(matches!(e.evaluate_from("s1", "coder_run", &CallAssessment { research: true, ..first("coder_run claude-plan other") }, Origin::Voice), Decision::Ask { .. }), "{mode:?}: another project asks");
        assert!(matches!(e.evaluate_from("s1", "coder_run", &first(key), Origin::Voice), Decision::Ask { .. }), "{mode:?}: a call that is not research asks every time");
        assert!(matches!(e.evaluate_from("s1", "coder_run", &plan(), Origin::Telegram), Decision::Ask { .. }), "{mode:?}: Telegram asks every time");
        assert!(matches!(e.evaluate_from("s1", "coder_run", &plan(), Origin::Agent), Decision::Ask { .. }), "{mode:?}: an outside agent asks every time");
        assert!(matches!(e.evaluate_from("s1", "coder_run", &plan().destructive("deletes files under /x"), Origin::Voice), Decision::Ask { .. }), "{mode:?}: a destructive job asks every time");
    }
}

#[test]
fn a_folder_the_owner_approves_in_the_card_asks_in_every_mode_even_with_a_rule() {
    let outside = first("coder_run claude-edit /srv/x").destructive("deletes files under /x");
    let e = PermissionEngine::new(PermissionMode::Full, vec![AllowRule { tool: "coder_run".into(), prefix: "coder_run".into() }]);
    assert!(matches!(e.evaluate("s", "coder_run", &outside), Decision::Ask { .. }));
}

/// remote.md section 9.2 A: from a phone the broker itself refuses a card that needs a Step-up, whatever handler asks; the window's own
/// answers do not change, and the record names the device that answered.
#[tokio::test]
async fn a_phone_cannot_allow_a_dangerous_card() {
    use crate::audit::remote::{scope, RemoteOrigin};
    use crate::permission::{ApprovalDecision as D, ApprovalKind, ApprovalRequest, ApprovalVia, PermissionBroker};
    let phone = || Some(RemoteOrigin { device: "d_1a2b3c4d".into(), name: "Pixel".into(), ..Default::default() });
    let card = |id: &str| ApprovalRequest {
        request_id: id.into(), session_id: "s".into(), call_id: "c".into(), tool: "shell".into(), kind: ApprovalKind::Tool, input: Value::Null, summary: String::new(), reason: String::new(),
        risk: Risk::High, privileged: false, destructive: false, can_remember: true, rule_key: String::new(), preview: None, agent: None, root_action: false, voice_ok: false, click_only: false, widens: false,
    };
    let broker = PermissionBroker::new(broadcast::channel(16).0, Duration::from_secs(5));
    let up = |request: ApprovalRequest| {
        let b = broker.clone();
        tokio::spawn(async move { b.request_answered(request, &CancellationToken::new()).await })
    };
    let shown = || async {
        while broker.pending().is_empty() {
            tokio::task::yield_now().await;
        }
    };
    let from_phone = |id: &'static str, d: D| scope(phone(), async { (broker.step_up_needed(id, &d), broker.resolve(id, d, ApprovalVia::Click)) });
    let answer = || D::Answer { answer: Value::Null };
    for dangerous in [ApprovalRequest { privileged: true, ..card("r") }, ApprovalRequest { destructive: true, ..card("r") }, ApprovalRequest { root_action: true, ..card("r") }] {
        let wait = up(dangerous);
        shown().await;
        for d in [D::AllowOnce, D::AllowSession, D::AllowAlways, answer()] {
            assert_eq!(from_phone("r", d.clone()).await, (true, false), "{d:?}: an answer allows a tool call too");
        }
        assert_eq!(broker.pending().len(), 1, "it still waits");
        assert_eq!(from_phone("r", D::Deny { reason: None }).await, (false, true), "a no needs nothing");
        assert_eq!(wait.await.unwrap(), (D::Deny { reason: None }, ApprovalVia::Click, phone()));
    }
    let wait = up(card("r"));
    shown().await;
    assert_eq!(from_phone("r", D::AllowAlways).await, (true, false), "a rule for ever needs one on any card");
    assert_eq!(from_phone("r", D::AllowOnce).await, (false, true));
    assert_eq!(wait.await.unwrap().2, phone());
    let wait = up(ApprovalRequest { destructive: true, ..card("r") });
    shown().await;
    assert!(broker.resolve("r", D::AllowAlways, ApprovalVia::Click), "the window's own click");
    assert_eq!(wait.await.unwrap().2, None);
}

/// remote.md section 10.2: the "for this conversation" of a phone ends with the phone; the owner's own at the machine stays.
#[test]
fn an_allowance_of_a_phone_ends_with_the_phone() {
    let phone = |id: &str| RemoteOrigin { device: id.into(), ..Default::default() };
    let rule = || AllowRule { tool: "shell".into(), prefix: "shell ls".into() };
    let mut ls = call(false, true, false);
    ls.rule_key = "shell ls".into();
    let allows = |e: &PermissionEngine| matches!(e.evaluate("A", "shell", &ls), Decision::Allow { .. });
    let e = PermissionEngine::new(PermissionMode::Ask, vec![]);
    let (one, two) = (phone("d_1"), phone("d_2"));
    e.add_session_rule_of("A", rule(), Some(one.clone()));
    assert!(allows(&e));
    one.stay.end();
    assert!(!allows(&e), "its stay is over");
    e.add_session_rule_of("A", rule(), Some(one.clone()));
    assert!(!allows(&e), "a click that was on its way");
    e.add_session_rule_of("A", rule(), Some(two.clone()));
    assert!(allows(&e), "another phone's own");
    e.forget_session_rules_of(|by| by.is_some_and(|by| by.device == "d_1"));
    assert!(allows(&e));
    e.forget_session_rules_of(|by| by.is_some_and(|by| by.device == "d_2"));
    assert!(!allows(&e));
    e.add_session_rule_of("A", rule(), Some(two));
    e.add_session_rule("A", rule());
    e.forget_session_rules_of(|by| by.is_some());
    assert!(allows(&e), "the owner allowed it at the machine too");
}

#[test]
fn unattended_work_is_judged_as_in_ask_whatever_the_mode_and_a_child_it_started_stays_so() {
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    let change = call(false, true, false);
    let asks = |session: &str| matches!(e.evaluate(session, "write_file", &change), Decision::Ask { .. });
    // A child the owner's own turn started is judged by the mode, also while a goal turn of its parent runs.
    e.child_starts("goal", "earlier");
    e.set_unattended("goal", true);
    e.child_starts("goal", "child");
    e.child_starts("child", "grandchild");
    for mode in [PermissionMode::Full, PermissionMode::Trusted, PermissionMode::Ask] {
        e.set_mode(mode);
        assert!(asks("goal") && asks("child") && asks("grandchild"), "{mode:?}");
        assert_eq!(e.mode_for("goal"), PermissionMode::Ask, "{mode:?}");
    }
    e.set_mode(PermissionMode::Full);
    assert!(!asks("other") && !asks("earlier"));
    assert_eq!((e.mode_for("other"), e.mode_for("child")), (PermissionMode::Full, PermissionMode::Ask));
    assert!(matches!(e.evaluate("goal", "read_file", &call(true, false, false)), Decision::Allow { .. }));
    e.set_mode(PermissionMode::ReadOnly);
    assert!(matches!(e.evaluate("goal", "write_file", &change), Decision::Deny { .. }));
    assert_eq!(e.mode_for("goal"), PermissionMode::ReadOnly);
    e.set_mode(PermissionMode::Full);
    // The turn ended: the conversation is the owner's again, its children stay as they were started.
    e.set_unattended("goal", false);
    assert!(!asks("goal") && asks("child") && asks("grandchild"));
    // The report of such a child starts a turn nobody attends; the owner's next turn takes that off.
    e.turn_starts("goal", TurnBy::Report);
    assert!(asks("goal"));
    e.turn_starts("goal", TurnBy::Owner);
    assert!(!asks("goal"));
    // A report in a conversation without such a child changes nothing.
    e.turn_starts("other", TurnBy::Report);
    assert!(!asks("other"));
}

/// What a goal turn left running without a child (a background command, a local media job) wakes a turn that nobody attends either,
/// as often as it reports, until the owner's own turn.
#[test]
fn the_driver_takes_off_only_its_own_mark_and_a_turn_its_own() {
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    e.set_unattended("s", true);
    // A report started the next turn before the driver heard that its goal turn ended.
    e.turn_starts("s", TurnBy::Report);
    e.set_unattended("s", false);
    assert!(e.is_unattended("s") && e.mode_for("s") == PermissionMode::Ask, "the woken turn keeps its mark");
    e.turn_ends("s");
    assert!(!e.is_unattended("s") && e.after_unattended("s"));
    // What the stored conversation says holds in an engine that has seen nothing (after a restart).
    let fresh = PermissionEngine::new(PermissionMode::Full, vec![]);
    fresh.turn_starts("s", TurnBy::Report);
    assert!(!fresh.is_unattended("s"));
    fresh.remember_unattended("s");
    fresh.turn_starts("s", TurnBy::Report);
    assert!(fresh.is_unattended("s"));
}

#[test]
fn a_report_after_unattended_work_starts_an_unattended_turn_until_the_owners_own_turn() {
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    let asks = |session: &str| matches!(e.evaluate(session, "write_file", &call(false, true, false)), Decision::Ask { .. });
    e.turn_starts("goal", TurnBy::Other);
    e.set_unattended("goal", true);
    e.set_unattended("goal", false);
    assert!(!asks("goal"), "between turns nothing runs");
    for _ in 0..2 {
        e.turn_starts("goal", TurnBy::Report);
        assert!(asks("goal"));
    }
    // A goal turn that failed and is tried again is a goal turn still.
    e.turn_starts("goal", TurnBy::Other);
    assert!(asks("goal"));
    e.turn_starts("elsewhere", TurnBy::Other);
    assert!(!asks("elsewhere"), "a task in a conversation where nothing unattended ran is judged by the mode");
    e.turn_starts("goal", TurnBy::Owner);
    assert!(!asks("goal"));
    e.turn_starts("goal", TurnBy::Report);
    assert!(!asks("goal"), "what the owner's own turn started reports to him");
}

#[test]
fn what_starts_work_for_later_asks_in_unattended_work_and_nowhere_else() {
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    // As the `tasks` tool: a change that needs no approval and widens what runs later.
    let mut later = call(false, false, false);
    later.widens = true;
    assert!(matches!(e.evaluate("goal", "tasks", &later), Decision::Allow { .. }));
    e.set_unattended("goal", true);
    for mode in [PermissionMode::Full, PermissionMode::Trusted, PermissionMode::Ask] {
        e.set_mode(mode);
        assert!(matches!(e.evaluate("goal", "tasks", &later), Decision::Ask { reason } if reason == STARTS_LATER), "{mode:?}");
        assert!(matches!(e.evaluate("other", "tasks", &later), Decision::Allow { .. }), "{mode:?}");
    }
}
