//! Factory flow part 2 (factory.md section 8): "add this to the list" in a typed chat, through the real agent loop and the real
//! `ask_owner` card, to exactly one ready ticket; and "Later" to none. The model is a script that copies the card the daemon wrote
//! into the refusal, so the words of the daemon are what reaches the card.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps, SendOutcome, TurnOpts};
use kagent_core::ask::{AskAccess, AskOwner, ASK_TOOL};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Role, ToolCall, TurnStatus, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::ToolRegistry;
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::tool::{TicketsCell, TicketsTool};
use super::*;
use crate::projects::Registry;

/// What the model of the script does at its n-th request; `Card` copies the card out of the last tool result.
#[derive(Clone)]
enum Step {
    Call(Value),
    Card,
    Say(&'static str),
}

struct Script {
    steps: Mutex<Vec<Step>>,
    /// The result of the tool the model read before each of its steps.
    seen: Mutex<Vec<String>>,
}

#[async_trait]
impl ModelClient for Script {
    async fn complete(&self, r: ModelRequest, _d: tokio::sync::mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        let last = r.messages.iter().rev().find(|m| m.role == Role::Tool).map(|m| m.content.clone()).unwrap_or_default();
        self.seen.lock().unwrap().push(last.clone());
        let step = self.steps.lock().unwrap().remove(0);
        let call = |name: &str, input: Value| ModelResponse { tool_calls: vec![ToolCall { id: format!("c{}", self.seen.lock().unwrap().len()), name: name.into(), input }], ..Default::default() };
        Ok(match step {
            Step::Call(input) => call("tickets", input),
            Step::Card => {
                let at = last.find("exactly as it is: ").expect("the refusal carries the card") + "exactly as it is: ".len();
                let card: Value = serde_json::Deserializer::from_str(&last[at..]).into_iter::<Value>().next().unwrap().unwrap();
                call(ASK_TOOL, card)
            }
            Step::Say(t) => ModelResponse { text: t.into(), ..Default::default() },
        })
    }
}

struct Rig {
    agent: Arc<Agent>,
    hub: Arc<Tickets>,
    script: Arc<Script>,
    session: String,
    events: broadcast::Receiver<AgentEvent>,
    _dir: tempfile::TempDir,
}

async fn rig(steps: Vec<Step>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = store.create("t").await.unwrap().id;
    let (etx, erx) = broadcast::channel(256);
    let hub = Tickets::new(dir.path().join("tickets"), etx.clone());
    let reg = Arc::new(Registry::open(&dir.path().join("config")));
    for (rel, name) in [("code/kagent", "KAgent"), ("code/zcode", "ZCode")] {
        let p = dir.path().join(rel);
        std::fs::create_dir_all(&p).unwrap();
        reg.add(&std::fs::canonicalize(p).unwrap().to_string_lossy(), Some(name)).unwrap();
    }
    hub.attach_projects(reg);
    let cell: TicketsCell = Default::default();
    let _ = cell.set(hub.clone());
    let access = AskAccess::default();
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(TicketsTool::new(cell)));
    tools.register(Arc::new(AskOwner::new(access.clone())));
    let script = Arc::new(Script { steps: Mutex::new(steps), seen: Mutex::new(vec![]) });
    let cfg = AgentConfig { model_ref: "fake::brain".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 12, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: script.clone(),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(30)),
        store,
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    access.attach(&agent);
    hub.attach(&agent);
    Rig { agent, hub, script, session, events: erx, _dir: dir }
}

async fn next_card(r: &mut Rig) -> ApprovalRequest {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let AgentEvent::ApprovalRequested(request) = r.events.recv().await.expect("events") {
                break request;
            }
        }
    })
    .await
    .expect("a card was raised")
}

fn answer(r: &Rig, card: &ApprovalRequest, what: Value) {
    assert!(r.agent.broker().resolve(&card.request_id, ApprovalDecision::Answer { answer: what }, ApprovalVia::Click));
}

fn labels(card: &ApprovalRequest) -> Vec<String> {
    card.input["questions"][0]["options"].as_array().unwrap().iter().map(|o| o["label"].as_str().unwrap().to_string()).collect()
}

fn add(extra: Value) -> Step {
    let mut base = json!({"action": "add", "title": "Fix the cache", "kind": "project"});
    base.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    Step::Call(base)
}

#[tokio::test]
async fn add_this_to_the_list_goes_through_two_cards_to_one_ready_ticket() {
    let mut r = rig(vec![
        add(json!({})),
        Step::Card,
        add(json!({"project": "KAgent", "answers": ["KAgent"]})),
        Step::Card,
        add(json!({"project": "KAgent", "done_when": ["the cache is under one gig"], "answers": ["KAgent", "the cache is under one gig"]})),
        Step::Say("added"),
    ])
    .await;
    let SendOutcome::Started { handle, .. } = r.agent.send_with(&r.session, "add this to the list".into(), Via::Text, TurnOpts::default()).await.unwrap() else { panic!("a turn") };
    let card = next_card(&mut r).await;
    assert_eq!(card.input["questions"][0]["header"], "Project");
    assert_eq!(labels(&card), ["KAgent", "ZCode", "This computer", "Later"], "the registry, this computer, and Later");
    assert!(r.hub.list(&Filter::default()).tickets.is_empty(), "nothing is stored before the ticket is ready");
    answer(&r, &card, json!({"Which project is it for?": "KAgent"}));
    let card = next_card(&mut r).await;
    assert_eq!((card.input["questions"][0]["header"].as_str(), labels(&card)), (Some("Done when"), vec!["Later".to_string()]));
    assert!(r.hub.list(&Filter::default()).tickets.is_empty(), "still nothing: the first answer made it half ready");
    answer(&r, &card, json!({"How will we know it worked?": "the cache is under one gig"}));
    let done = handle.wait().await;
    assert_eq!(done.status, TurnStatus::Completed, "{:?}", done.error);
    let all = r.hub.list(&Filter::default()).tickets;
    assert_eq!(all.len(), 1, "exactly one ticket");
    let t = &all[0];
    assert!(t.ready && t.kind == Some(Kind::Project) && t.project.as_deref().is_some_and(|p| p.ends_with("kagent")), "{t:?}");
    assert_eq!(t.done_when, ["the cache is under one gig"]);
    let notes: Vec<(&By, &str)> = t.notes.iter().map(|n| (&n.by, n.text.as_str())).collect();
    assert_eq!(notes, [(&By::Owner, "KAgent"), (&By::Owner, "the cache is under one gig")], "his answers, verbatim, as his notes");
    let seen = r.script.seen.lock().unwrap().clone();
    assert!(seen[1].contains("still missing:\n- which project is it for"), "{}", seen[1]);
    assert!(seen[1].contains("Later"), "the way out is in the card");
}

#[tokio::test]
async fn later_ends_it_with_no_ticket_and_an_add_after_it_is_refused() {
    let mut r = rig(vec![add(json!({})), Step::Card, add(json!({"project": "KAgent", "done_when": ["x"]})), Step::Say("I did not add it: I still need the project.")]).await;
    let SendOutcome::Started { handle, .. } = r.agent.send_with(&r.session, "add this to the list".into(), Via::Text, TurnOpts::default()).await.unwrap() else { panic!("a turn") };
    let card = next_card(&mut r).await;
    answer(&r, &card, json!({"Which project is it for?": "Later"}));
    let done = handle.wait().await;
    assert_eq!(done.status, TurnStatus::Completed, "{:?}", done.error);
    assert!(r.hub.list(&Filter::default()).tickets.is_empty(), "no ticket");
    let seen = r.script.seen.lock().unwrap().clone();
    assert!(seen[3].contains("the owner chose Later: nothing was added"), "an add that ignores Later is refused by the daemon: {}", seen[3]);
    // He writes again: the wish is his and the guard is over.
    let r2 = &r;
    assert!(super::context::chose_later(&r2.agent.messages(&r2.session).await.unwrap()));
}

#[tokio::test]
async fn an_answer_he_never_gave_is_refused() {
    let mut r = rig(vec![add(json!({})), Step::Card, add(json!({"project": "ZCode", "done_when": ["x"], "answers": ["ZCode"]})), Step::Say("ok")]).await;
    let SendOutcome::Started { handle, .. } = r.agent.send_with(&r.session, "add this to the list".into(), Via::Text, TurnOpts::default()).await.unwrap() else { panic!("a turn") };
    let card = next_card(&mut r).await;
    answer(&r, &card, json!({"Which project is it for?": "KAgent"}));
    let _ = handle.wait().await;
    assert!(r.hub.list(&Filter::default()).tickets.is_empty());
    let seen = r.script.seen.lock().unwrap().clone();
    assert!(seen[3].contains("is not the owner's own words"), "the model cannot answer for him: {}", seen[3]);
}
