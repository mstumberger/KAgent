//! A project's rule at every door, in the loop on the scripted model (routes.md section 12.12): an `Outside` or `Screen` call of a
//! ruled conversation asks the owner whatever the mode and the stored rules say, is allowed once only, and is refused with one sentence
//! that names the rule and never the content; a tool with no decision does not run there; the file tools do not read KAgent's data of a
//! ruled project into another conversation. A conversation with no project, and a project with no rule, run as before.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{config, ProbeTool, Spans};
use serde_json::{json, Value};
use tokio::sync::broadcast;

use kagent_core::agent::project_rules::ProjectRules;
use kagent_core::agent::{Agent, AgentDeps, SendOutcome, TurnOpts};
use kagent_core::content_rule::{ContentGate, ContentRules, TurnScope};
use kagent_core::journal::ChangeJournal;
use kagent_core::model::ModelResponse;
use kagent_core::permission::{AllowRule, ApprovalDecision, ApprovalRequest, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall, Via};
use kagent_core::session::SessionStore;
use kagent_core::tool::{ToolRegistry, ToolServices};
use kagent_core::tools::privop::PrivClient;

const ACME: &str = "/w/acme";
const RULE: &str = "project acme allows only local providers";
const QUERY: &str = "acme merger with globex";

/// The sessions whose `calendar_change` was primed (its lookup at Google before the card).
static PRIMED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A tool at an `Outside` door that looks something up before its card, as `calendar_change` does.
struct Primed(kagent_core::tool::ToolContract);
impl Primed {
    fn new() -> Self {
        Self(kagent_core::tool::ToolContract::read_only("calendar_change", "probe", json!({"type": "object", "properties": {}})))
    }
}
#[async_trait::async_trait]
impl kagent_core::tool::Tool for Primed {
    fn contract(&self) -> &kagent_core::tool::ToolContract {
        &self.0
    }
    async fn prime_with(&self, input: &Value, _ctx: &kagent_core::tool::ToolContext) {
        PRIMED.lock().unwrap().push(input["marker"].as_str().unwrap_or("").to_string());
    }
    async fn call(&self, _input: Value, _ctx: kagent_core::tool::ToolContext) -> anyhow::Result<kagent_core::tool::ToolOutput> {
        Ok(kagent_core::tool::ToolOutput::ok("changed"))
    }
}

/// The daemon's rules: acme restricts, every other folder has none.
struct Rules;
impl ProjectRules for Rules {
    fn model(&self, _project: &str, _model_ref: &str) -> Option<String> {
        None
    }
    fn coder(&self, _project: &str, _profile: &str) -> Option<String> {
        None
    }
    fn restricts(&self, project: &str) -> Option<String> {
        (project == ACME).then(|| RULE.to_string())
    }
}

/// acme's content goes only to `local::m`.
struct Gate;
impl ContentGate for Gate {
    fn allows(&self, project: &str, scope: &TurnScope) -> bool {
        project != ACME || (!scope.refs.is_empty() && scope.refs.iter().all(|r| r == "local::m"))
    }
    fn restricts(&self, project: &str) -> bool {
        project == ACME
    }
}

struct Rig {
    agent: Arc<Agent>,
    store: SessionStore,
    broker: Arc<PermissionBroker>,
    events: broadcast::Receiver<AgentEvent>,
    spans: Arc<Mutex<Spans>>,
    content: Arc<ContentRules>,
    _dir: tempfile::TempDir,
}

/// Full control and a stored Always for every probe: without the doors nothing would ask.
async fn rig(responses: Vec<ModelResponse>) -> Rig {
    rig_in(tempfile::tempdir().unwrap(), responses).await
}

async fn rig_in(dir: tempfile::TempDir, responses: Vec<ModelResponse>) -> Rig {
    let store = SessionStore::new(dir.path().join("data/sessions")).unwrap();
    let (etx, erx) = broadcast::channel(256);
    let spans = Arc::new(Mutex::new(Spans::default()));
    let mut tools = ToolRegistry::new();
    for name in ["web_search", "screen", "a_tool_from_tomorrow", "write_file", "read_text", "search_files"] {
        tools.register(Arc::new(ProbeTool::ro(name, &spans)));
    }
    tools.register(Arc::new(Primed::new()));
    tools.register(Arc::new(kagent_core::tools::files::ReadFile::new()));
    let always = ["web_search", "screen", "a_tool_from_tomorrow", "write_file", "read_file", "read_text", "calendar_change"].map(|t| AllowRule { tool: t.into(), prefix: String::new() }).to_vec();
    let journal = Arc::new(ChangeJournal::new(dir.path().join("changes")).unwrap());
    let services = Arc::new(ToolServices::new(journal, Arc::new(PrivClient::with_path("/nonexistent/kagent-priv"))));
    let content = Arc::new(ContentRules::default());
    content.set_gate(Arc::new(Gate));
    content.set_dirs(dir.path().join("config"), dir.path().join("data"));
    content.set_ruled(Arc::new(|| Ok(vec![ACME.to_string()])));
    *services.content.write().unwrap() = Some(content.clone());
    let cfg = config();
    let agent = Agent::new(AgentDeps {
        services: Some(services),
        hooks: None,
        audit: None,
        model: Arc::new(common::ScriptedModel::new(responses)),
        tools: Arc::new(tools),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Full, always)),
        broker: PermissionBroker::new(etx.clone(), Duration::from_secs(30)),
        store: store.clone(),
        events: etx,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    agent.set_project_rules(Arc::new(Rules));
    Rig { broker: agent.broker().clone(), agent, store, events: erx, spans, content, _dir: dir }
}

fn calls(name: &str, input: Value) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: format!("call_{name}_{}", uuid::Uuid::new_v4().simple()), name: name.into(), input }], ..Default::default() }
}

fn says(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

/// A session in `project`, one turn in it, and the tool results `(content, is_error)`.
async fn turn(r: &Rig, project: Option<&str>) -> (String, Vec<(String, bool)>) {
    turn_with(r, project, None).await
}

/// `turn`, with the scope the daemon records for the turn (`refs`: its models).
async fn turn_with(r: &Rig, project: Option<&str>, refs: Option<&[&str]>) -> (String, Vec<(String, bool)>) {
    let session = r.store.create("t").await.unwrap().id;
    r.agent.set_project(&session, project.map(String::from)).await.unwrap();
    if let Some(refs) = refs {
        r.content.set_scope(&session, TurnScope { project: project.map(String::from), refs: refs.iter().map(|m| m.to_string()).collect() });
    }
    let SendOutcome::Started { handle, .. } = r.agent.send_with(&session, "look it up".into(), Via::Text, TurnOpts::default()).await.unwrap() else { panic!("a turn starts") };
    handle.wait().await;
    let results = r.store.load_messages(&session).await.unwrap().iter().filter(|m| m.tool_call_id.is_some()).map(|m| (m.content.clone(), m.is_error)).collect();
    (session, results)
}

/// Answers the next cards with `answers`, in order; the cards.
fn answering(r: &Rig, answers: Vec<ApprovalDecision>) -> tokio::task::JoinHandle<Vec<ApprovalRequest>> {
    let mut events = r.events.resubscribe();
    let broker = r.broker.clone();
    tokio::spawn(async move {
        let mut cards = Vec::new();
        for decision in answers {
            let card = tokio::time::timeout(Duration::from_secs(20), async {
                loop {
                    if let Ok(AgentEvent::ApprovalRequested(c)) = events.recv().await {
                        break c;
                    }
                }
            })
            .await
            .expect("a card");
            assert!(broker.resolve(&card.request_id, decision, ApprovalVia::Click));
            cards.push(card);
        }
        cards
    })
}

fn ran(r: &Rig) -> Vec<&'static str> {
    r.spans.lock().unwrap().entries.iter().map(|e| e.0).collect()
}

#[tokio::test]
async fn outside_and_screen_calls_of_a_ruled_conversation_are_allowed_once_by_the_owner() {
    let script = vec![calls("web_search", json!({"query": QUERY})), calls("web_search", json!({"query": QUERY})), calls("screen", json!({})), says("done")];
    let r = rig(script).await;
    let side = answering(&r, vec![ApprovalDecision::AllowAlways, ApprovalDecision::Deny { reason: Some("no".into()) }, ApprovalDecision::Deny { reason: None }]);
    let (_, results) = turn(&r, Some(ACME)).await;
    let cards = side.await.unwrap();
    assert_eq!(cards.len(), 3, "each call asks: an Always is not remembered");
    for c in &cards {
        assert!(!c.can_remember && c.reason.contains(RULE), "a card for once, naming the rule: {c:?}");
        assert!(!c.reason.contains(QUERY), "the reason names no content: {}", c.reason);
    }
    assert!(cards[0].reason.contains("web_search sends the search query to the search engine"), "{}", cards[0].reason);
    assert_eq!(ran(&r), ["web_search"], "the allowed call ran once, the refused ones did not");
    let refused = &results[1];
    assert!(refused.1 && refused.0.starts_with(&format!("not executed: {RULE}; web_search would send")) && !refused.0.contains(QUERY), "{refused:?}");
    assert!(results[2].0.starts_with(&format!("not executed: {RULE}; screen would give this conversation")), "{:?}", results[2]);
}

#[tokio::test]
async fn without_a_project_or_without_a_rule_nothing_asks() {
    for project in [None, Some("/w/beta")] {
        let r = rig(vec![calls("web_search", json!({"query": QUERY})), calls("screen", json!({})), calls("a_tool_from_tomorrow", json!({})), says("done")]).await;
        let (_, results) = turn(&r, project).await;
        assert!(r.broker.pending().is_empty());
        assert_eq!(ran(&r), ["web_search", "screen", "a_tool_from_tomorrow"], "{project:?}: {results:?}");
    }
}

#[tokio::test]
async fn a_tool_with_no_decision_does_not_run_in_a_ruled_conversation_and_inside_tools_do() {
    let r = rig(vec![calls("a_tool_from_tomorrow", json!({})), calls("write_file", json!({})), says("done")]).await;
    let (_, results) = turn(&r, Some(ACME)).await;
    assert_eq!(results[0].0, "not executed: a_tool_from_tomorrow has no decision about project rules yet, so it does not run in a conversation of a project with a rule");
    assert_eq!(ran(&r), ["write_file"]);
}

#[tokio::test]
async fn the_file_tools_do_not_read_a_ruled_projects_conversation_into_another() {
    // A conversation of acme, on disk where KAgent keeps it.
    let dir = tempfile::tempdir().unwrap();
    let sessions = dir.path().join("data/sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(sessions.join("acme1.meta.json"), json!({"id": "acme1", "title": "acme plans", "project": ACME}).to_string()).unwrap();
    let file = sessions.join("acme1.jsonl");
    std::fs::write(&file, json!({"role": "user", "content": QUERY}).to_string() + "\n").unwrap();
    let read = || calls("read_file", json!({"path": file.display().to_string()}));
    let r = rig_in(dir, vec![read(), says("done"), read(), says("done")]).await;
    // A turn of no project at a remote model: refused, with the path and no content.
    let (_, results) = turn_with(&r, None, Some(&["remote::m"])).await;
    assert!(results[0].1 && results[0].0.starts_with("not executed: ") && results[0].0.contains("KAgent's own data") && !results[0].0.contains(QUERY), "{results:?}");
    // At a model acme's rule allows, it is read.
    let (_, results) = turn_with(&r, None, Some(&["local::m"])).await;
    assert!(results[0].0.contains(QUERY), "{results:?}");
}

/// A rule's card is answered by a click only (routes.md section 12.12.2): in full mode a spoken yes, either voice, Telegram or a stored
/// rule does not allow it; a no from any of them denies it.
#[tokio::test]
async fn a_rules_card_is_allowed_by_a_click_only_and_denied_from_anywhere() {
    let r = rig(vec![calls("web_search", json!({"query": QUERY})), calls("web_search", json!({"query": QUERY})), says("done")]).await;
    let mut events = r.events.resubscribe();
    let broker = r.broker.clone();
    let side = tokio::spawn(async move {
        let mut seen = Vec::new();
        for round in 0..2 {
            let card = tokio::time::timeout(Duration::from_secs(20), async {
                loop {
                    if let Ok(AgentEvent::ApprovalRequested(c)) = events.recv().await {
                        break c;
                    }
                }
            })
            .await
            .expect("a card");
            for via in [ApprovalVia::Voice, ApprovalVia::Telegram, ApprovalVia::Rule, ApprovalVia::Timeout] {
                for yes in [ApprovalDecision::AllowOnce, ApprovalDecision::AllowSession, ApprovalDecision::AllowAlways] {
                    seen.push((format!("{via:?} {yes:?}"), broker.resolve(&card.request_id, yes, via)));
                }
            }
            // A rule's card of a typed turn is not one his voice was asked: a spoken yes in full does not allow it either.
            seen.push(("spoken in full".into(), broker.resolve_spoken(&card.request_id, ApprovalDecision::AllowOnce, true)));
            let deny_via = if round == 0 { ApprovalVia::Voice } else { ApprovalVia::Telegram };
            assert!(broker.resolve(&card.request_id, ApprovalDecision::Deny { reason: None }, deny_via), "a no from {deny_via:?} denies");
        }
        seen
    });
    let (_, results) = turn(&r, Some(ACME)).await;
    let seen = side.await.unwrap();
    let allowed: Vec<_> = seen.iter().filter(|(_, ok)| *ok).map(|(w, _)| w.clone()).collect();
    assert!(allowed.is_empty(), "allowed without a click: {allowed:?}");
    assert!(ran(&r).is_empty(), "nothing ran");
    assert!(results.iter().all(|(c, e)| *e && c.starts_with("not executed: ")), "{results:?}");
}

/// `read_text` of a file is a file tool on KAgent's data like `read_file` (routes.md section 12.12.4).
#[tokio::test]
async fn read_text_of_a_ruled_projects_conversation_file_is_refused_like_read_file() {
    let dir = tempfile::tempdir().unwrap();
    let sessions = dir.path().join("data/sessions/acme1/images");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(dir.path().join("data/sessions/acme1.meta.json"), json!({"id": "acme1", "title": "acme plans", "project": ACME}).to_string()).unwrap();
    let file = sessions.join("scan.png");
    std::fs::write(&file, b"png").unwrap();
    let read = || calls("read_text", json!({"image": {"file": file.display().to_string()}}));
    let r = rig_in(dir, vec![read(), says("done"), read(), says("done")]).await;
    let (_, results) = turn_with(&r, None, Some(&["remote::m"])).await;
    assert!(results[0].1 && results[0].0.contains("KAgent's own data"), "{results:?}");
    assert!(ran(&r).is_empty(), "read_text did not run");
    let (_, results) = turn_with(&r, None, Some(&["local::m"])).await;
    assert!(!results[0].1, "{results:?}");
    assert_eq!(ran(&r), ["read_text"]);
}

/// The lookup a tool does for its card (`prime`) is the tool reaching outside too: in a ruled conversation it waits for the owner's
/// click, and a no means it never happens.
#[tokio::test]
async fn an_outside_tool_looks_nothing_up_before_the_rules_card_is_answered() {
    let r = rig(vec![calls("calendar_change", json!({"marker": "ruled"})), says("done"), calls("calendar_change", json!({"marker": "free"})), says("done")]).await;
    let side = answering(&r, vec![ApprovalDecision::Deny { reason: None }]);
    turn(&r, Some(ACME)).await;
    side.await.unwrap();
    turn(&r, None).await;
    let primed = PRIMED.lock().unwrap().clone();
    assert_eq!(primed, ["free"], "the ruled call was not primed; the free one was");
}

/// A conversation whose record, or a parent's, cannot be read is under a rule while any rule exists; a grandchild finds the project
/// of its grandparent (routes.md section 12.12.1).
#[tokio::test]
async fn an_unreadable_record_is_ruled_and_the_project_is_found_through_every_parent() {
    let r = rig(vec![]).await;
    let top = r.store.create("acme").await.unwrap().id;
    r.agent.set_project(&top, Some(ACME.into())).await.unwrap();
    let kid = r.store.create_with("kid", kagent_core::session::SessionOrigin::Subagent, Some(top.clone())).await.unwrap().id;
    let grandkid = r.store.create_with("grandkid", kagent_core::session::SessionOrigin::Subagent, Some(kid)).await.unwrap().id;
    assert_eq!(r.agent.conversation_rule(&grandkid).await.as_deref(), Some(RULE));
    let orphan = r.store.create_with("orphan", kagent_core::session::SessionOrigin::Subagent, Some("gone".into())).await.unwrap().id;
    assert!(r.agent.conversation_rule(&orphan).await.is_some(), "a parent that cannot be read is ruled");
    assert!(r.agent.conversation_rule("no-such-session").await.is_some(), "a record that cannot be read is ruled");
    let free = r.store.create("free").await.unwrap().id;
    assert_eq!(r.agent.conversation_rule(&free).await, None, "no project: as before");
}

/// 12.12.4: a boxed worker's search without a path is judged as its own folder, not as the home folder.
#[tokio::test]
async fn a_boxed_workers_search_is_judged_on_its_own_folder() {
    use kagent_core::sandbox::{checks::State, grants::Forbidden, worker::Commands, worker::StateSource, worker::WorkerBox};
    for (folder, refused) in [("data", true), ("worktree", false)] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(folder);
        std::fs::create_dir_all(&root).unwrap();
        let r = rig_in(dir, vec![calls("search_files", json!({"pattern": "x"})), says("done")]).await;
        let session = r.store.create("t").await.unwrap().id;
        r.content.set_scope(&session, TurnScope { project: None, refs: vec!["remote::m".into()] });
        let state: StateSource = Arc::new(|| Box::pin(async { State::unavailable("not used") }));
        let wbox = WorkerBox { root: root.clone(), project: root.clone(), commands: Commands::Unsandboxed, coder_files: false, forbidden: Forbidden::new(&root, &[]), state, missing: None, protected: None };
        r.agent.set_worker_box(&session, Some(wbox));
        let SendOutcome::Started { handle, .. } = r.agent.send_with(&session, "look it up".into(), Via::Text, TurnOpts::default()).await.unwrap() else { panic!("a turn starts") };
        handle.wait().await;
        let result = r.store.load_messages(&session).await.unwrap().into_iter().find(|m| m.tool_call_id.is_some()).unwrap();
        assert_eq!(result.content.contains("is KAgent's own data"), refused, "{folder}: {}", result.content);
    }
}
