//! side-question.md section 7, the rest: who may not ask, `waits`, the stored key, the 300 s an answer has to begin, and the record of
//! the owner's answer to the price (section 5). A scripted model, a temporary folder, no network.

mod common;
use common::*;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use kagent_core::agent::side::{SideError, SideStarted, SideStatus};
use kagent_core::agent::spend::rules::{Caps, Spent};
use kagent_core::agent::spend::{Charge, Priced, Spend};
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::audit::AuditLog;
use kagent_core::journal::ChangeJournal;
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{ApprovalDecision, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, Message, TurnStatus, Usage, Via};
use kagent_core::session::{SessionOrigin, SessionStore};
use kagent_core::tool::{ToolRegistry, ToolServices};
use kagent_core::tools::privop::PrivClient;

const KEY: &str = "sk-stored-0123456789";

fn say(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

struct R {
    agent: Arc<Agent>,
    store: SessionStore,
    broker: Arc<PermissionBroker>,
    events: broadcast::Receiver<AgentEvent>,
    session: String,
    /// The conversation's choice of a model: a test changes it between two requests.
    chosen: Arc<Mutex<String>>,
    dir: tempfile::TempDir,
}

/// An agent with the daemon's redactor (it knows `KEY`) and an audit log, over `client`.
async fn rig(client: Arc<dyn ModelClient>) -> R {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let meta = store.create("t").await.unwrap();
    let (etx, erx) = broadcast::channel(256);
    let mut tools = ToolRegistry::new();
    tools.register(Arc::new(ProbeTool::mut_("probe_c", &Arc::default())));
    let services = Arc::new(ToolServices::new(Arc::new(ChangeJournal::new(dir.path().join("journal")).unwrap()), Arc::new(PrivClient::with_path("/nonexistent/kagent-priv"))));
    *services.redact.write().unwrap() = Some(Arc::new(|text: &str| text.replace(KEY, "<redacted>")));
    let chosen = Arc::new(Mutex::new("fake::test".to_string()));
    let (cfg, now) = (AgentConfig { context_tokens: 131_072, system_prompt: format!("STATIC {KEY} words\n").into(), ..config() }, chosen.clone());
    let agent = Agent::new(AgentDeps {
        services: Some(services),
        hooks: None,
        audit: Some(Arc::new(AuditLog::open(&dir.path().join("audit.jsonl")).unwrap())),
        model: client,
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(120)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| AgentConfig { model_ref: now.lock().unwrap().clone(), ..cfg.clone() }),
        on_rules_changed: None,
    });
    R { broker: agent.broker().clone(), agent, store, events: erx, session: meta.id, chosen, dir }
}

impl R {
    async fn turn(&self, text: &str) {
        self.agent.send(&self.session, text.into(), Via::Text).await.unwrap();
        assert_eq!(self.agent.wait_idle(&self.session).await.status, TurnStatus::Completed);
    }

    async fn ask(&self, question: &str, accept: Option<i64>) -> Result<SideStarted, SideError> {
        self.agent.ask_side(&self.session, question, accept).await
    }

    /// Every event of the side question up to its last one: state, text, error.
    async fn events(&mut self) -> Vec<(SideStatus, String, Option<String>)> {
        let mut all = Vec::new();
        loop {
            // No deadline of the test's own: one of them runs on a paused clock.
            if let AgentEvent::SideAnswer { state, text, error, .. } = self.events.recv().await.unwrap() {
                all.push((state, text, error));
                if state != SideStatus::Writing {
                    return all;
                }
            }
        }
    }

    /// The approval records of the audit log, oldest first.
    fn approvals(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.dir.path().join("audit.jsonl")).unwrap();
        text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|r| r["kind"] == "approval").collect()
    }
}

fn refused(r: Result<SideStarted, SideError>) -> String {
    match r {
        Err(SideError::Refused(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

#[tokio::test]
async fn the_session_of_a_run_and_of_a_coding_agent_is_refused_and_no_model_is_asked() {
    let model = ScriptedModel::new(vec![]);
    let r = rig(Arc::new(model.clone())).await;
    let mut run = r.store.create("run").await.unwrap();
    run.origin = SessionOrigin::Run;
    r.store.save_meta(&run).await.unwrap();
    // A coder's session as its meta file has it (config.md section 11).
    let mut coder = serde_json::to_value(r.store.create("coder").await.unwrap()).unwrap();
    coder["coder"] = json!({"tool": "claude", "profile": "claude-edit", "project": "/tmp/project"});
    let coder: kagent_core::session::SessionMeta = serde_json::from_value(coder).unwrap();
    assert!(coder.coder.is_some() && coder.origin == SessionOrigin::Chat, "refused for the coder, not for its origin");
    r.store.save_meta(&coder).await.unwrap();
    for id in [&run.id, &coder.id] {
        r.store.append(id, &[Message::user("a job")]).await.unwrap();
        assert_eq!(refused(r.agent.ask_side(id, "what runs?", None).await), "A side question is asked in a conversation, not in the session of a subagent, a run or a coding agent.");
    }
    assert!(model.requests.lock().unwrap().is_empty());
}

/// Models of `local::` run on this machine (free); another one has a price, and `ask` is the line at which the owner is asked.
struct Prices {
    ask: Option<i64>,
}

impl Spend for Prices {
    fn caps(&self) -> Caps {
        Caps { currency: "USD".into(), ask_per_request: self.ask, per_conversation_per_day: None, per_day: None }
    }
    fn price(&self, model: &str) -> Priced {
        if model.starts_with("local::") {
            Priced::Free
        } else {
            Priced::Input(1_000_000)
        }
    }
    fn spent(&self, _: &str) -> Spent {
        Spent::default()
    }
    fn answered(&self, _: &str, _: &str, _: &Usage) -> Charge {
        Charge { micro: Some(7), currency: "USD".into(), estimated: true }
    }
}

#[tokio::test]
async fn waits_is_said_for_a_local_model_whose_turn_runs_and_another_local_model_is_refused() {
    let call = ModelResponse { tool_calls: vec![call("c1", "probe_c")], ..Default::default() };
    let model = ScriptedModel::new(vec![say("hi"), say("one"), call, say("two"), say("three"), say("done")]);
    let mut r = rig(Arc::new(model.clone())).await;
    r.agent.set_spend(Arc::new(Prices { ask: None }));
    *r.chosen.lock().unwrap() = "local::a".into();
    r.turn("hello").await;
    let idle = r.ask("one?", None).await.unwrap();
    assert_eq!((idle.model.as_str(), idle.waits), ("local::a", false), "no turn runs: nothing to wait for");
    r.events().await;

    // The turn now waits for the owner's answer to a card: it runs.
    r.agent.send(&r.session, "do it".into(), Via::Text).await.unwrap();
    let AgentEvent::ApprovalRequested(card) = wait_event(&mut r.events, 10, |e| matches!(e, AgentEvent::ApprovalRequested(_))).await else { unreachable!() };
    let busy = r.ask("two?", None).await.unwrap();
    assert_eq!((busy.model.as_str(), busy.waits), ("local::a", true));
    assert_eq!(r.events().await.last().unwrap().1, "two");

    let asked = model.requests.lock().unwrap().len();
    *r.chosen.lock().unwrap() = "local::b".into();
    assert_eq!(refused(r.ask("load another?", None).await), "The running turn uses another local model: ask when it is done.");
    assert_eq!(model.requests.lock().unwrap().len(), asked, "the other local model was not asked");

    // A model of a provider answers beside the turn's local one.
    *r.chosen.lock().unwrap() = "cloud::c".into();
    let cloud = r.ask("three?", None).await.unwrap();
    assert_eq!((cloud.model.as_str(), cloud.waits), ("cloud::c", false));
    assert_eq!(r.events().await.last().unwrap().1, "three");

    *r.chosen.lock().unwrap() = "local::a".into();
    assert!(r.broker.resolve(&card.request_id, ApprovalDecision::AllowOnce, ApprovalVia::Click));
    assert_eq!(r.agent.wait_idle(&r.session).await.status, TurnStatus::Completed);
}

/// Answers the first request at once; every later one after `takes`, and streams `first` before that.
struct Slow {
    inner: ScriptedModel,
    first: Option<ModelDelta>,
    takes: Duration,
}

#[async_trait]
impl ModelClient for Slow {
    async fn complete(&self, request: ModelRequest, deltas: mpsc::UnboundedSender<ModelDelta>, cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        if !self.inner.requests.lock().unwrap().is_empty() {
            if let Some(first) = &self.first {
                let _ = deltas.send(first.clone());
            }
            tokio::time::sleep(self.takes).await;
        }
        self.inner.complete(request, deltas, cancel).await
    }
}

#[tokio::test]
async fn a_stored_key_is_in_no_event_of_an_answer_or_of_a_failure() {
    let model = ScriptedModel::scripted(vec![Ok(say("hi")), Ok(say(&format!("the key is {KEY} here"))), Err(format!("401: the key {KEY} was refused"))]);
    let first = Some(ModelDelta::Text(format!("the key {KEY} is being written")));
    let mut r = rig(Arc::new(Slow { inner: model, first, takes: Duration::from_millis(50) })).await;
    r.turn("hello").await;
    r.ask("what is the key?", None).await.unwrap();
    // The model streams the key and then answers with it.
    let written = r.events().await;
    assert_eq!(written[0], (SideStatus::Writing, "the key <redacted> is being".to_string(), None), "the last word is held back, the key is not shown");
    assert_eq!(written.last().unwrap(), &(SideStatus::Done, "the key is <redacted> here".to_string(), None));
    r.ask("and again?", None).await.unwrap();
    let failed = r.events().await;
    assert_eq!(failed.last().unwrap().2.as_deref(), Some("401: the key <redacted> was refused"));
    for (_, text, error) in written.iter().chain(&failed) {
        assert!(!text.contains(KEY) && !error.as_deref().unwrap_or_default().contains(KEY), "{text} {error:?}");
    }
}

#[tokio::test]
async fn an_answer_that_has_not_begun_after_300_s_fails_and_one_that_began_is_waited_for() {
    for (begins, ends) in [(false, SideStatus::Failed), (true, SideStatus::Done)] {
        let first = begins.then(|| ModelDelta::Reasoning("thinking".into()));
        let model = ScriptedModel::new(vec![say("hi"), say("late"), say("next")]);
        let mut r = rig(Arc::new(Slow { inner: model.clone(), first, takes: Duration::from_secs(400) })).await;
        r.turn("hello").await;
        // From here the clock is the test's: it jumps to the next timer when nothing else can run.
        tokio::time::pause();
        let start = tokio::time::Instant::now();
        r.ask("are you there?", None).await.unwrap();
        let (state, text, error) = r.events().await.pop().unwrap();
        let took = start.elapsed().as_secs();
        tokio::time::resume();
        assert_eq!(state, ends, "begins: {begins}");
        if begins {
            assert_eq!((text.as_str(), error, took), ("late", None, 400), "it began in time, so it may take longer than the limit");
        } else {
            assert_eq!((error.as_deref(), took), (Some("the model did not begin to answer within 300 s"), 300));
            assert_eq!(model.requests.lock().unwrap().len(), 1, "the request that never began reached no answer");
        }
    }
}

#[tokio::test]
async fn the_owners_answer_to_the_price_is_in_the_audit_log_yes_or_no() {
    let model = ScriptedModel::new(vec![say("hi"), say("beside")]);
    let mut r = rig(Arc::new(model.clone())).await;
    r.turn("hello").await;
    assert!(!r.agent.side_decline(&r.session), "no price was said");
    r.agent.set_spend(Arc::new(Prices { ask: Some(1) }));
    let Err(SideError::Cost { estimate_micro, tokens, .. }) = r.ask("a dear one", None).await else { panic!("sent without asking") };
    assert!(r.approvals().is_empty(), "the price alone is no answer");

    // Cancel on the price.
    assert!(r.agent.side_decline(&r.session));
    assert!(!r.agent.side_decline(&r.session), "one price, one answer");
    assert!(!r.agent.side_decline("no-such-session"));
    let records = r.approvals();
    let no = &records[0];
    assert_eq!((records.len(), no["sessionId"].as_str()), (1, Some(r.session.as_str())));
    assert_eq!(no["data"], json!({"tool": "spend", "summary": "Side question", "model": "fake::test", "tokens": tokens, "estimateMicro": estimate_micro, "currency": "USD", "decision": "deny"}));
    assert_eq!(model.requests.lock().unwrap().len(), 1, "nothing was sent");

    // Ask on the price: the yes is recorded, and it leaves no price behind to say no to.
    assert!(matches!(r.ask("a dear one", None).await, Err(SideError::Cost { .. })));
    r.ask("a dear one", Some(estimate_micro)).await.unwrap();
    assert_eq!(r.events().await.last().unwrap().1, "beside");
    let records = r.approvals();
    assert_eq!((records.len(), records[1]["data"]["decision"].as_str(), records[1]["data"]["estimateMicro"].as_i64()), (2, Some("allowOnce"), Some(estimate_micro)));
    assert!(!r.agent.side_decline(&r.session));

    // A deleted conversation takes its price with it.
    assert!(matches!(r.ask("a dear one", None).await, Err(SideError::Cost { .. })));
    r.agent.delete_session(&r.session).await.unwrap();
    assert!(!r.agent.side_decline(&r.session));
    assert_eq!(r.approvals().len(), 2);
}

/// Every model is free here.
struct Free;

impl Spend for Free {
    fn caps(&self) -> Caps {
        Caps { currency: "USD".into(), ask_per_request: Some(1), per_conversation_per_day: None, per_day: None }
    }
    fn price(&self, _: &str) -> Priced {
        Priced::Free
    }
    fn spent(&self, _: &str) -> Spent {
        Spent::default()
    }
    fn answered(&self, _: &str, _: &str, _: &Usage) -> Charge {
        Charge { micro: None, currency: "USD".into(), estimated: false }
    }
}

#[tokio::test]
async fn a_price_that_was_said_does_not_outlive_a_question_that_needed_none() {
    let model = ScriptedModel::new(vec![say("hi"), say("beside")]);
    let mut r = rig(Arc::new(model.clone())).await;
    r.turn("hello").await;
    r.agent.set_spend(Arc::new(Prices { ask: Some(1) }));
    assert!(matches!(r.ask("a dear one", None).await, Err(SideError::Cost { .. })));
    // The model has no price now (the owner chose a local one): the next question is sent without asking.
    r.agent.set_spend(Arc::new(Free));
    r.ask("a free one", None).await.unwrap();
    assert_eq!(r.events().await.last().unwrap().1, "beside");
    // The old price is gone with it: closing the panel records no "no" to a price nobody sees.
    assert!(!r.agent.side_decline(&r.session));
    assert!(r.approvals().is_empty(), "{:?}", r.approvals());
}
