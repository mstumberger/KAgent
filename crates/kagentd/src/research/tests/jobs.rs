//! The job: from the owner's click to the report, Stop, a restart, a deleted conversation.

use super::*;

#[tokio::test]
async fn from_the_question_to_the_report_in_the_conversation_and_no_turn_starts() {
    let r = rig().await;
    let mut events = r.research.deps.events.subscribe();
    let job = r.begin().await;
    let done = r.when(&job.id, |j| j.delivered).await;
    assert_eq!((done.state, done.pages, done.by, done.model.ends_with("::m")), (State::Done, 2, By::Owner, true));
    let report = done.report.as_ref().unwrap();
    assert_eq!(report.claims[0].quote, FACT);
    assert!(report.sources.iter().any(|s| s.url.ends_with("/b")), "where the redirect ended: {:?}", report.sources);
    // The page that leads to an address inside is refused by the guard, and its words do not name the address.
    assert!(report.open.iter().any(|n| n.contains("it leads to an address KAgent does not open")), "{:?}", report.open);
    assert!(!r.fake.requests().iter().any(|q| q.target.contains("secret")) && !report.open.join(" ").contains("secret"));
    // Plan, two pages, gaps, report.
    assert_eq!((done.micro, cost_of(&done).micro), (50_000, Some(50_000)));

    let said = r.reports().await;
    assert_eq!((said.len(), said[0].via), (1, Via::Agent));
    assert!(said[0].content.starts_with(crate::web::fetch::UNTRUSTED) && said[0].content.contains("It opened in 1932."), "{}", said[0].content);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(r.asked("chat"), 0, "a report starts no turn");
    let mut last = None;
    while let Ok(e) = events.try_recv() {
        if let AgentEvent::ResearchUpdated { state, step, pages, .. } = e {
            last = Some((state, step, pages));
        }
    }
    assert_eq!(last, Some((State::Done, Step::Write, 2)));

    let one = api::whole(&done);
    assert!(one["markdown"].as_str().unwrap().contains("1932") && one["found"].is_null(), "{one}");
    let all = api::list(&r.research, &r.session).await.unwrap_or_else(|e| panic!("{}", e.2));
    let new = &all["new"];
    assert_eq!((new["depth"].as_str(), new["priced"].as_bool(), new["depths"][1]["maxCost"].as_str()), (Some("normal"), Some(true), Some("0.50")), "{new}");
    assert!(new["refusal"].is_null() && new["model"].as_str().unwrap().ends_with("::m"), "{new}");
    assert_eq!((all["research"][0]["hasReport"].as_bool(), all["research"][0]["report"].is_null()), (Some(true), true));
    let file = r.dir.path().join(FOLDER).join(&r.session).join(format!("{}.json", job.id));
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(file).unwrap().permissions()) & 0o777, 0o600);
}

#[tokio::test]
async fn what_is_asked_is_checked_and_one_runs_at_a_time() {
    let r = rig().await;
    for bad in [
        json!({}),
        json!({"question": "  "}),
        json!({"question": "x".repeat(1_001)}),
        json!({"question": "x", "depth": "endless"}),
        json!({"question": "x", "sites": ["not a site"]}),
        json!({"question": "x", "maxCost": "0"}),
        json!({"question": "x", "maxCost": "-1"}),
        json!({"question": "x", "model": "p::other"}),
    ] {
        assert_eq!(r.post(bad.clone()).await.map(|_| ()).unwrap_err().0, StatusCode::BAD_REQUEST, "{bad}");
    }
    assert_eq!(api::ask(&r.research, "gone", &json!({"question": "x"})).await.map(|_| ()).unwrap_err().0, StatusCode::NOT_FOUND);
    r.model.held.store(true, Ordering::SeqCst);
    let first = r.begin().await;
    assert_eq!(r.post(json!({"question": "x"})).await.map(|_| ()).unwrap_err().0, StatusCode::CONFLICT, "one per conversation");
    let store = r.agent.store();
    let (second, third) = (store.create("2").await.unwrap().id, store.create("3").await.unwrap().id);
    api::ask(&r.research, &second, &json!({"question": "x"})).await.map(|_| ()).unwrap_or_else(|e| panic!("{}", e.2));
    assert!(api::ask(&r.research, &third, &json!({"question": "x"})).await.map(|_| ()).unwrap_err().2.contains("2 researches run"), "two in the daemon");
    r.research.stop_all();
    let ended = r.when(&first.id, |j| j.state != State::Running).await;
    assert_eq!((ended.state, ended.report.is_none(), r.reports().await.len()), (State::Failed, true, 0), "Stop all ends it with no report");

    let child = store.create_with("c", SessionOrigin::Subagent, Some(r.session.clone())).await.unwrap().id;
    assert_eq!(api::ask(&r.research, &child, &json!({"question": "x"})).await.map(|_| ()).unwrap_err().0, StatusCode::CONFLICT);
    let chosen = std::mem::replace(&mut r.research.deps.settings.write().unwrap().chat_model, "nobody::x".into());
    let none = r.post(json!({"question": "x"})).await.map(|_| ()).unwrap_err();
    assert!(none.0 == StatusCode::CONFLICT && none.2.contains("nobody::x cannot be used (unknown model)"), "{}", none.2);
    r.research.deps.settings.write().unwrap().chat_model = chosen;
    r.set(json!({"search": {"engines": []}}));
    let off = r.post(json!({"question": "x"})).await.map(|_| ()).unwrap_err();
    assert!(off.0 == StatusCode::CONFLICT && off.2.contains("web search is off"), "{}", off.2);
}

#[tokio::test]
async fn stop_writes_what_there_is_and_the_report_waits_for_the_running_turn() {
    let r = rig().await;
    r.model.held.store(true, Ordering::SeqCst);
    let job = r.begin().await;
    while r.asked("read") < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let now = r.research.get(&r.session, &job.id).unwrap();
    assert_eq!((now.step, now.searches, now.pages), (Step::Read, 1, 0), "a window that opens while the first page is read");
    // One page is answered, the other still waits.
    r.model.go.notify_one();
    r.when(&job.id, |j| j.found.claims.len() == 1).await;
    r.model.chat_held.store(true, Ordering::SeqCst);
    r.agent.send(&r.session, "hello".into(), Via::Text).await.unwrap();
    assert!(r.research.stop(&r.session, &job.id));
    let done = r.when(&job.id, |j| j.state != State::Running).await;
    assert_eq!((done.state, done.report.as_ref().unwrap().claims.len(), done.found == Default::default()), (State::Partial, 1, true));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(r.reports().await.len(), 0, "the running turn is not touched");
    r.model.chat_held.store(false, Ordering::SeqCst);
    r.model.chat_go.notify_one();
    r.when(&job.id, |j| j.delivered).await;
    let all = r.agent.messages(&r.session).await.unwrap();
    assert!(all.last().unwrap().content.contains("The report of the research") && all[all.len() - 2].content == "fine", "after the turn's answer");
    assert_eq!(r.asked("chat"), 1);
    assert!(!r.research.stop(&r.session, &job.id), "it is over");
}

#[tokio::test]
async fn a_restart_keeps_what_was_found_and_the_report_is_written_from_it() {
    let r = rig().await;
    r.model.held.store(true, Ordering::SeqCst);
    let job = r.begin().await;
    while r.asked("read") < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    r.model.go.notify_one();
    let cut = r.when(&job.id, |j| j.found.claims.len() == 1).await;
    r.research.stop_all();
    r.when(&job.id, |j| j.state != State::Running).await;
    // The file as a daemon that was killed left it.
    r.research.store.save(&cut).unwrap();
    r.research.recover();
    assert_eq!(r.research.get(&r.session, &job.id).unwrap().state, State::Interrupted);
    let before = r.asked("read");
    r.research.write(&r.session, &job.id).await.unwrap();
    let done = r.when(&job.id, |j| j.delivered).await;
    let report = done.report.as_ref().unwrap();
    assert_eq!((done.state, report.claims.len(), r.asked("read")), (State::Done, 1, before), "nothing more is read");
    assert!(report.open.iter().any(|n| n.contains("KAgent was stopped while it ran")), "{:?}", report.open);
    assert!(done.micro > cut.micro, "what it cost before counts too");
    assert!(matches!(r.research.write(&r.session, &job.id).await, Err(NoStart::Conflict(_))));

    // A report that did not reach its conversation goes there at the next start, once.
    r.research.store.save(&Record { delivered: false, ..done.clone() }).unwrap();
    r.research.recover();
    r.when(&job.id, |j| j.delivered).await;
    r.research.recover();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(r.reports().await.len(), 2);
}

#[tokio::test]
async fn a_deleted_conversation_takes_its_research_with_it() {
    let r = rig().await;
    r.model.held.store(true, Ordering::SeqCst);
    r.begin().await;
    while r.asked("read") < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    r.research.forget(&r.session);
    r.agent.delete_session(&r.session).await.unwrap();
    while !r.research.live.lock().unwrap().is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!r.dir.path().join(FOLDER).join(&r.session).exists(), "a late save makes no folder");
    assert!(r.agent.store().meta(&r.session).await.is_err());
    assert!(r.research.get("../sessions", "x").is_none() && r.research.get(&r.session, "../x").is_none());
}

#[tokio::test]
async fn a_fault_inside_ends_the_job_and_frees_its_place() {
    let r = rig().await;
    r.model.breaks.store(true, Ordering::SeqCst);
    let job = r.begin().await;
    let ended = r.when(&job.id, |j| j.state != State::Running).await;
    assert!(ended.state == State::Failed && ended.error.unwrap().contains("went wrong"));
    r.model.breaks.store(false, Ordering::SeqCst);
    while !r.research.live.lock().unwrap().is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    r.begin().await;
}

#[tokio::test]
async fn the_owners_sites_hold_on_every_redirect_and_a_secret_leaves_in_no_request() {
    let r = rig().await;
    let job = r.post(json!({"question": "How old is sk-secret?", "without": ["pinned.test"]})).await.unwrap_or_else(|e| panic!("{}", e.2));
    assert!(!job.question.contains("sk-secret"));
    let done = r.when(&job.id, |j| j.delivered).await;
    assert!(done.report.unwrap().sources.iter().all(|s| s.host != "pinned.test"));
    assert!(!r.fake.admitted().iter().any(|a| a.contains(ALIAS)), "it is not even asked for: {:?}", r.fake.admitted());
    // The step of a redirect: refused before anything is sent to it.
    let allow = |address: &str| !address.ends_with("/b");
    let web = &r.research.deps.web;
    let before = r.fake.seen("/b").len();
    assert!(web.read_page(&r.fake.url("/moved"), false, &allow).await.is_err_and(|e| matches!(e, crate::web::fetch::NoPage::Plain(crate::web::Fail::LeftOut, _))));
    assert_eq!(r.fake.seen("/b").len(), before);
}
