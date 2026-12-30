//! Who may read and answer (security review of the core, commit 2).

use std::time::Duration;

use kagent_core::agent::{SendOutcome, TurnOpts};
use kagent_core::audit::remote::{scope, RemoteOrigin};
use kagent_core::model::CallSource;
use kagent_core::permission::{ApprovalDecision, ApprovalVia};
use kagent_core::protocol::{AgentEvent, Role, Via};
use kagent_core::session::SessionOrigin;
use kagent_core::tool::PrivilegeMethod;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::test_rig::Rig;
use super::tests_runs::repo;
use super::tests_tool::{call, desk, Desk};

fn phone() -> RemoteOrigin {
    RemoteOrigin { device: "d_1".into(), name: "phone".into(), ..Default::default() }
}

impl Desk {
    /// A turn of the owner that came `via`, in which the model makes `input`: the cards and what the tool answered.
    async fn turn(&self, via: Via, input: Value) -> (usize, String) {
        let session = self.agent.store().create("s").await.unwrap().id;
        self.model.0.lock().unwrap().push_back(vec![call(input)]);
        let mut rx = self.events.subscribe();
        let SendOutcome::Started { handle, .. } = self.agent.send_with(&session, "do it".into(), via, TurnOpts { by_owner: true, ..Default::default() }).await.unwrap() else { panic!() };
        let waiting = tokio::spawn(handle.wait());
        let mut cards = 0;
        while !waiting.is_finished() {
            if let Ok(Ok(AgentEvent::ApprovalRequested(q))) = tokio::time::timeout(Duration::from_millis(10), rx.recv()).await {
                cards += 1;
                self.agent.broker().resolve(&q.request_id, ApprovalDecision::Deny { reason: None }, ApprovalVia::Click);
            }
        }
        let messages = self.agent.messages(&session).await.unwrap();
        (cards, messages.iter().filter(|m| m.role == Role::Tool).map(|m| m.content.clone()).collect())
    }
}

/// Point 2 (a).
#[tokio::test]
async fn behind_a_paired_device_every_action_is_refused() {
    let d = desk(true).await;
    repo(&d.r, "work", &[".env"]);
    for action in ["list", "report", "selftest"] {
        let (_, _, text) = scope(Some(phone()), d.chat(json!({"action": action}))).await;
        assert!(text.contains("not executed") && text.contains("paired device") && !text.contains("work"), "{action}: {text}");
    }
}

/// Point 2 (b): the card of a run is allowed at the machine only.
#[tokio::test]
async fn the_card_of_a_run_is_not_allowed_from_a_phone_or_telegram() {
    let d = desk(true).await;
    let t = repo(&d.r, "work", &[".env"]);
    let (agent, session, input) = (d.agent.clone(), d.session.clone(), call(json!({"action": "run", "target": t.id, "check": "inventory"})));
    let mut rx = d.events.subscribe();
    let running = tokio::spawn(kagent_core::model::CALL_SOURCE.scope(CallSource::Chat, async move { agent.execute_call(&session, "turn", &input, &CancellationToken::new(), PrivilegeMethod::None).await }));
    let card = loop {
        if let Ok(AgentEvent::ApprovalRequested(q)) = rx.recv().await {
            break q;
        }
    };
    let broker = d.agent.broker();
    let yes = scope(Some(phone()), async { broker.resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click) }).await;
    assert!(!yes, "a phone's yes");
    assert!(!broker.resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Telegram), "Telegram's yes");
    assert!(broker.resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click), "the window's yes");
    running.await.unwrap();
}

/// security-checks.md section 10: one click each time. A spoken yes, also in `full`, leaves the card waiting.
#[tokio::test]
async fn the_card_of_a_run_takes_a_click_and_no_spoken_yes() {
    let d = desk(true).await;
    let t = repo(&d.r, "work", &[".env"]);
    let (agent, session, input) = (d.agent.clone(), d.session.clone(), call(json!({"action": "run", "target": t.id, "check": "inventory"})));
    let mut rx = d.events.subscribe();
    let running = tokio::spawn(kagent_core::model::CALL_SOURCE.scope(CallSource::Chat, async move { agent.execute_call(&session, "turn", &input, &CancellationToken::new(), PrivilegeMethod::None).await }));
    let card = loop {
        if let Ok(AgentEvent::ApprovalRequested(q)) = rx.recv().await {
            break q;
        }
    };
    let broker = d.agent.broker();
    assert!(!broker.resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Voice), "a spoken yes");
    assert!(!broker.resolve_spoken(&card.request_id, ApprovalDecision::AllowOnce, true), "a spoken yes in full");
    assert!(card.click_only && !card.voice_ok, "voice says it is answered on the screen");
    assert_eq!(broker.pending().len(), 1, "it still waits");
    assert!(broker.resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click), "the click");
    running.await.unwrap();
}

/// Point 2 (c).
#[tokio::test]
async fn telegram_starts_no_run_and_gets_counts_only() {
    let d = desk(true).await;
    let t = repo(&d.r, "work", &[".env"]);
    d.chat(json!({"action": "run", "target": t.id, "check": "inventory"})).await;
    let (cards, text) = d.turn(Via::Telegram, json!({"action": "run", "target": t.id, "check": "inventory"})).await;
    assert!(cards == 0 && text.contains("not executed") && text.contains("Telegram"), "{cards} {text}");
    for action in ["list", "report"] {
        let (_, text) = d.turn(Via::Telegram, json!({"action": action})).await;
        assert!(text.contains(&t.id) && !text.contains(".env") && !text.contains(&t.value), "{action}: {text}");
    }
    let (_, text) = d.turn(Via::Telegram, json!({"action": "report"})).await;
    assert!(text.contains("1 medium"), "{text}");
}

/// The conversation's channel decides, not the kind of the turn: also a turn typed in the window or an agent turn inside a Telegram
/// conversation; and a conversation that cannot be told is not at this machine.
#[tokio::test]
async fn any_turn_of_a_telegram_conversation_gets_counts_and_starts_no_run() {
    let d = desk(true).await;
    let t = repo(&d.r, "work", &[".env"]);
    let telegram = d.agent.store().create_with("s", SessionOrigin::Telegram, None).await.unwrap().id;
    for via in [Via::Telegram, Via::Text] {
        let SendOutcome::Started { handle, .. } = d.agent.send_with(&telegram, "hello".into(), via, TurnOpts { by_owner: true, ..Default::default() }).await.unwrap() else { panic!() };
        handle.wait().await;
        let (cards, _, text) = d.run(&telegram, "turn", CallSource::Chat, json!({"action": "run", "target": t.id, "check": "inventory"})).await;
        assert!(cards.is_empty() && text.contains("not executed") && text.contains("Telegram"), "{via:?}: {text}");
        for action in ["list", "report"] {
            let (_, _, text) = d.run(&telegram, "turn", CallSource::Chat, json!({"action": action})).await;
            assert!(text.contains(&t.id) && !text.contains(".env") && !text.contains(&t.value), "{via:?} {action}: {text}");
        }
    }
    for action in ["list", "report"] {
        let (_, _, text) = d.run("no-such-conversation", "turn", CallSource::Chat, json!({"action": action})).await;
        assert!(text.contains(&t.id) && !text.contains(&t.value), "unknown, {action}: {text}");
    }
    assert!(d.r.records.kept.lock().unwrap().is_empty(), "nothing ran");
}

/// security-checks.md section 10: details only in the owner's chat. A task, workflow, alert or voice conversation, and a turn of a chat
/// that no message of the owner started (a captured page, the screen watch), get outcomes and counts, also with a local model.
#[tokio::test]
async fn every_other_conversation_than_the_owners_chat_gets_counts_only() {
    let d = desk(true).await;
    let t = repo(&d.r, "work", &[".env"]);
    d.r.sec.add_target(super::settings::Kind::Site, "example.org", Some("Shop front")).unwrap();
    d.chat(json!({"action": "run", "target": t.id, "check": "inventory"})).await;
    let hidden = [".env", t.value.as_str(), "work", "example.org", "Shop front"];
    let check = |what: &str, action: &str, text: &str| {
        assert!(text.contains(&t.id) && text.contains("on the page") && !hidden.iter().any(|h| text.contains(h)), "{what} {action}: {text}");
        assert!(action != "report" || text.contains("inventory ran") && text.contains("1 medium"), "{what}: {text}");
    };
    for origin in [SessionOrigin::Task, SessionOrigin::Run, SessionOrigin::Alert, SessionOrigin::Voice] {
        let other = d.agent.store().create_with("s", origin, None).await.unwrap().id;
        // Also after the owner's own message in it: the conversation decides.
        let SendOutcome::Started { handle, .. } = d.agent.send_with(&other, "hello".into(), Via::Text, TurnOpts { by_owner: true, ..Default::default() }).await.unwrap() else { panic!() };
        handle.wait().await;
        for action in ["list", "report"] {
            let (_, _, text) = d.run(&other, "turn", CallSource::Chat, json!({"action": action})).await;
            check(&format!("{origin:?}"), action, &text);
        }
    }
    // A chat conversation, in a turn that a captured page or the screen watch started.
    for via in [Via::Text, Via::Watch] {
        let chat = d.agent.store().create("s").await.unwrap().id;
        for action in ["list", "report"] {
            d.model.0.lock().unwrap().push_back(vec![call(json!({"action": action}))]);
            let SendOutcome::Started { handle, .. } = d.agent.send_with(&chat, "from a page".into(), via, TurnOpts::default()).await.unwrap() else { panic!() };
            handle.wait().await;
            let messages = d.agent.messages(&chat).await.unwrap();
            let text = &messages.iter().rev().find(|m| m.role == Role::Tool).unwrap().content;
            check(&format!("unasked {via:?}"), action, text);
        }
    }
    // The owner's own chat.
    for action in ["list", "report"] {
        let (_, _, text) = d.chat(json!({"action": action})).await;
        assert!(text.contains(&t.value) && !text.contains("on the page"), "{action}: {text}");
    }
}

/// Point 7: a `think` or pipeline voice turn.
#[tokio::test]
async fn a_voice_turn_has_no_security_check_at_all() {
    let d = desk(true).await;
    let t = repo(&d.r, "work", &[".env"]);
    for input in [json!({"action": "run", "target": t.id, "check": "inventory"}), json!({"action": "list"}), json!({"action": "report"}), json!({"action": "selftest"})] {
        let (cards, text) = d.turn(Via::Voice, input.clone()).await;
        assert!(cards == 0 && text.contains("not executed") && !text.contains(".env"), "{input}: {cards} {text}");
    }
    assert!(d.r.records.kept.lock().unwrap().is_empty(), "nothing ran");
}

/// Point 9.
#[tokio::test]
async fn list_gives_a_cloud_model_no_path_host_or_label() {
    let d = desk(false).await;
    repo(&d.r, "work", &[".env"]);
    d.r.sec.add_target(super::settings::Kind::Site, "example.org", Some("Shop front")).unwrap();
    let (_, _, text) = d.chat(json!({"action": "list"})).await;
    assert!(text.contains("repo") && text.contains("proven") && !text.contains("work") && !text.contains("example.org") && !text.contains("Shop front"), "{text}");
}

/// Point 12: what a refusal or a failed proof says stays on the page.
#[tokio::test]
async fn a_failed_proof_gives_the_model_no_address_and_no_redirect_host() {
    let d = desk(true).await;
    let (t, _) = d.r.site("example.org");
    let run = json!({"action": "run", "target": t.id, "check": "proof"});
    d.r.net.resolves_to(&["10.1.2.3"]);
    let (_, _, text) = d.chat(run.clone()).await;
    assert!(!text.contains("10.1.2.3") && text.contains("on the page"), "{text}");
    d.r.net.resolves_to(&[]);
    *d.r.net.answer.lock().unwrap() = Some(Ok(super::proof::Answer { status: 302, location: Some("https://elsewhere.example.net/".into()), ..Default::default() }));
    let (_, _, text) = d.chat(run).await;
    let (_, _, report) = d.chat(json!({"action": "report"})).await;
    assert!(!text.contains("redirect to") && !report.contains("redirect to"), "{text}\n{report}");
    assert!(d.r.sec.store.proof(&t).unwrap().problem.unwrap().contains("elsewhere.example.net"), "the page has it");
}

/// What `GET /seccheck/findings` serialises.
fn answered(r: &Rig) -> String {
    json!({"findings": r.sec.store.findings(None, None, r.sec.now()).unwrap(), "assets": r.sec.store.assets(None).unwrap()}).to_string()
}

fn stored(dir: &std::path::Path, needle: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(stored(&path, needle));
        } else if String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains(needle) {
            found.push(path.display().to_string());
        }
    }
    found
}

/// Point 6: a secret inside a file name.
#[tokio::test]
async fn a_secret_in_a_file_name_is_redacted_everywhere() {
    let d = desk(true).await;
    // Built from pieces so that no secret-shaped literal is in the source.
    let secret = format!("ghp_{}", "Ab3dE9fGh2".repeat(4));
    let t = repo(&d.r, "work", &[]);
    let dir = std::path::Path::new(&t.value);
    std::fs::create_dir_all(dir.join("backup")).unwrap();
    std::fs::write(dir.join(format!("backup/{secret}.pem")), "made up\n").unwrap();
    assert!(kagent_core::gitsafe::command(dir, "add", &["-A"]).unwrap().status().unwrap().success());
    let (_, _, ran) = d.chat(json!({"action": "run", "target": t.id, "check": "inventory"})).await;
    let (_, _, report) = d.chat(json!({"action": "report"})).await;
    let route = answered(&d.r);
    assert!(route.contains("backup/") && route.contains(".pem") && !route.contains(&secret), "{route}");
    assert!(!ran.contains(&secret) && !report.contains(&secret), "{report}");
    assert!(!d.r.records.kept.lock().unwrap().iter().any(|k| k.to_string().contains(&secret)));
    assert_eq!(stored(&d.r.sec.store.dir, &secret), Vec::<String>::new());
}
