//! The tool: a card in every mode, unattended work, subagents, a project with a rule.

use super::*;

async fn precheck(r: &Rig, session: &str) -> Option<String> {
    r.tool.precheck(&json!({"question": "How old is the bridge?"}), &ctx(session)).await
}

fn ctx(session: &str) -> ToolContext {
    ToolContext { session_id: session.into(), call_id: "c1".into(), ..ToolContext::standalone(Duration::from_secs(5), 10_000) }
}

/// The card of the running turn.
async fn card(r: &Rig) -> kagent_core::permission::ApprovalRequest {
    for _ in 0..1_000 {
        if let Some(c) = r.agent.broker().pending().into_iter().next() {
            return c;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no card");
}

#[tokio::test]
async fn full_control_asks_too_and_the_card_shows_everything() {
    let r = rig().await;
    r.agent.send(&r.session, "research it".into(), Via::Text).await.unwrap();
    let c = card(&r).await;
    let shown = c.preview.clone().unwrap_or_default();
    assert!(c.tool == "research" && !c.can_remember, "{c:?}");
    for part in ["How old is the bridge?", "Up to 15 pages, 10 searches, 15 minutes", "at most 0.50 USD", "::m"] {
        assert!(shown.contains(part), "{part} in {shown}");
    }
    assert_eq!((r.asked("plan"), r.research.list(&r.session).len()), (0, 0), "nothing before the yes");
    r.agent.broker().resolve(&c.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click);
    r.agent.wait_idle(&r.session).await;
    let job = r.research.list(&r.session).remove(0);
    assert_eq!(job.by, By::Agent);
    r.when(&job.id, |j| j.delivered).await;
    assert_eq!(r.reports().await.len(), 1);
}

#[tokio::test]
async fn a_no_starts_nothing() {
    let r = rig().await;
    r.agent.send(&r.session, "research it".into(), Via::Text).await.unwrap();
    let c = card(&r).await;
    r.agent.broker().resolve(&c.request_id, ApprovalDecision::Deny { reason: None }, ApprovalVia::Click);
    r.agent.wait_idle(&r.session).await;
    assert_eq!((r.asked("plan"), r.research.list(&r.session).len()), (0, 0));
}

#[tokio::test]
async fn unattended_work_needs_the_owners_amount_and_stays_inside_it() {
    let r = rig().await;
    for origin in [SessionOrigin::Task, SessionOrigin::Alert, SessionOrigin::Telegram] {
        let s = r.agent.store().create_with("t", origin, None).await.unwrap().id;
        assert!(precheck(&r, &s).await.unwrap().contains("research.unattendedCost"), "{origin:?}");
        let out = r.tool.call(json!({"question": "x"}), ctx(&s)).await.unwrap();
        assert!(out.is_error && out.content.contains("research.unattendedCost"), "the call looks again: {}", out.content);
    }
    r.set(json!({"research": {"unattendedCost": "0.10"}}));
    let task = r.agent.store().create_with("t", SessionOrigin::Task, None).await.unwrap().id;
    r.till.unseen.store(true, Ordering::SeqCst);
    assert!(precheck(&r, &task).await.unwrap().contains("price"), "an amount nobody can count is no limit");
    r.till.unseen.store(false, Ordering::SeqCst);
    // No card waits for anybody, and the depth the model asked for does not count.
    let input = json!({"question": "How old is the bridge?", "depth": "thorough"});
    r.tool.prime_with(&input, &ctx(&task)).await;
    let site = kagent_core::tool::CallSite { session_id: &task, call_id: "c1", origin: Default::default(), started_by: None };
    let a = r.tool.assess_for(&input, &site);
    assert!(!a.needs_approval && !a.always_ask && !a.full_asks);
    let again = r.tool.assess_for(&input, &site);
    assert!(again.needs_approval && again.full_asks, "once for each lookup");
    let out = r.tool.call(input, ctx(&task)).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    let job = r.research.list(&task).remove(0);
    assert_eq!((job.by, job.depth, job.max_cost), (By::Unattended, Depth::Quick, 100_000));
    // The amount is for work nobody watches: the owner's chat has its card all the same.
    r.tool.prime_with(&json!({"question": "x"}), &ctx(&r.session)).await;
    let site = kagent_core::tool::CallSite { session_id: &r.session, ..site };
    assert!(r.tool.assess_for(&json!({"question": "x"}), &site).full_asks);
}

#[tokio::test]
async fn a_subagent_and_an_outside_agent_never_research() {
    let r = rig().await;
    r.set(json!({"research": {"unattendedCost": "0.10"}}));
    let child = r.agent.store().create_with("c", SessionOrigin::Subagent, Some(r.session.clone())).await.unwrap().id;
    for (session, who) in [(child.as_str(), "a subagent"), ("agent:x", "an outside agent"), ("gone", "cannot be read")] {
        assert!(precheck(&r, session).await.unwrap().contains(who), "{session}");
        assert!(r.tool.call(json!({"question": "x"}), ctx(session)).await.unwrap().is_error);
    }
}

#[tokio::test]
async fn a_projects_rule_decides_the_model_and_travels_with_every_request() {
    let r = rig().await;
    let folder = r.dir.path().join("acme");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = std::fs::canonicalize(folder).unwrap().display().to_string();
    let store = r.agent.store();
    let with = |origin| {
        let folder = folder.clone();
        async move {
            let mut meta = store.create_with("p", origin, None).await.unwrap();
            meta.project = Some(folder);
            store.save_meta(&meta).await.unwrap();
            meta.id
        }
    };
    let (chat, task) = (with(SessionOrigin::Chat).await, with(SessionOrigin::Task).await);
    r.set(json!({"research": {"unattendedCost": "0.10"}, "projectRules": {"rules": {&folder: {"mode": "localOnly"}}}}));
    let refused = api::ask(&r.research, &chat, &json!({"question": "x"})).await.map(|_| ()).unwrap_err();
    assert!(refused.0 == StatusCode::CONFLICT && refused.2.contains("allows only local providers"), "{}", refused.2);
    let provider = r.research.deps.settings.read().unwrap().chat_model.split_once("::").unwrap().0.to_string();
    r.set(json!({"projectRules": {"rules": {&folder: {"mode": "allow", "providers": [provider]}}}}));
    assert!(precheck(&r, &task).await.unwrap().contains("provider rule"), "nobody is there to answer the rule's card");
    assert_eq!(precheck(&r, &chat).await, None, "with the owner the card asks");
    api::ask(&r.research, &chat, &json!({"question": "x"})).await.map(|_| ()).unwrap_or_else(|e| panic!("{}", e.2));
    while !r.research.live.lock().unwrap().is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let asked = r.model.asked.lock().unwrap();
    assert!(asked.len() >= 4 && asked.iter().all(|(_, p)| p.as_deref() == Some(folder.as_str())), "{asked:?}");
}
