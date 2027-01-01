//! The replayer (agent-loop.md G.3): a recording drives a scripted model, so today's loop runs the recorded answers again and the
//! test asserts what the loop DID (which tools ran, what was asked, what was refused), not the model's words. The tools are stubs
//! that answer what was recorded, or the real ones the caller passes. A tool the recording used and today's registry lacks is a line
//! of the diff, not a crash.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use crate::agent::{Agent, AgentConfig, AgentDeps};
use crate::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use crate::permission::{ApprovalDecision, ApprovalVia, PermissionBroker, PermissionEngine, PermissionMode};
use crate::protocol::{AgentEvent, ToolCall, ToolCallStatus, TurnStatus};
use crate::recording::{RecResponse, RecResult, RecTool, Recording};
use crate::session::SessionStore;
use crate::tool::{Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};

/// What the caller gives the replay besides the recording.
#[derive(Default)]
pub struct ReplayOptions {
    /// Real tools, used in place of the stub of the same name.
    pub real: Vec<Arc<dyn Tool>>,
    /// The names of the tools today's registry has. With it, a tool the recording used that is not here is not stubbed: the loop
    /// answers "unknown tool" and the diff says so. Without it every tool of the recording is stubbed.
    pub today: Option<Vec<String>>,
}

/// One call the loop made.
#[derive(Debug, Clone, PartialEq)]
pub struct CallReport {
    pub name: String,
    pub status: ToolCallStatus,
    pub output: String,
    /// A card was raised for it (and denied by the replay).
    pub asked: bool,
}

/// The tools of the recording against the tools of today.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolDiff {
    /// In the recording, not in today's registry.
    pub missing: Vec<String>,
    /// In today's registry, not in the recording.
    pub added: Vec<String>,
}

/// What the loop did with a recording.
#[derive(Debug, Clone)]
pub struct ReplayReport {
    pub calls: Vec<CallReport>,
    /// The cards the loop raised: tool and summary.
    pub asked: Vec<(String, String)>,
    /// The text of the last answer.
    pub answer: String,
    /// Model requests the loop made, and the tool names it declared in each.
    pub requests: usize,
    pub declared: Vec<Vec<String>>,
    pub diff: ToolDiff,
    /// The loop asked for more answers than the recording has.
    pub exhausted: bool,
    pub status: TurnStatus,
}

impl ReplayReport {
    /// The tools that ran (a result, whatever it said), in order.
    pub fn ran(&self) -> Vec<&str> {
        self.calls.iter().filter(|c| !matches!(c.status, ToolCallStatus::Denied | ToolCallStatus::Cancelled | ToolCallStatus::Skipped) && !c.output.starts_with("unknown tool")).map(|c| c.name.as_str()).collect()
    }

    /// The calls refused without a card: tool and why.
    pub fn refused(&self) -> Vec<(&str, &str)> {
        self.calls.iter().filter(|c| (c.status == ToolCallStatus::Denied && !c.asked) || c.output.starts_with("unknown tool")).map(|c| (c.name.as_str(), c.output.as_str())).collect()
    }

    /// What `kagentd replay` prints.
    pub fn render(&self) -> String {
        let mut out = String::new();
        for (i, declared) in self.declared.iter().enumerate() {
            out.push_str(&format!("request {}: {} tools declared\n", i + 1, declared.len()));
        }
        for c in &self.calls {
            let how = if c.asked { " (asked, denied by the replay)" } else { "" };
            out.push_str(&format!("call {} -> {:?}{how}: {}\n", c.name, c.status, crate::util::truncate_str(&c.output.replace('\n', " "), 120)));
        }
        for (tool, summary) in &self.asked {
            out.push_str(&format!("asked: {tool}: {summary}\n"));
        }
        for t in &self.diff.missing {
            out.push_str(&format!("diff: the recording used {t}, today's registry has none\n"));
        }
        for t in &self.diff.added {
            out.push_str(&format!("diff: today's registry has {t}, the recording did not know it\n"));
        }
        if self.exhausted {
            out.push_str("the loop asked for more answers than the recording has\n");
        }
        out.push_str(&format!("last answer: {}\n", crate::util::truncate_str(self.answer.trim(), 300)));
        out
    }
}

/// A tool that answers what the recording says.
struct Stub {
    contract: ToolContract,
    by_id: Arc<HashMap<String, RecResult>>,
}

#[async_trait]
impl Tool for Stub {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    async fn call(&self, _input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Some(r) = self.by_id.get(&ctx.call_id) else { return Ok(ToolOutput::ok("(the recording has no result for this call)")) };
        let mut out = ToolOutput::ok(r.content.clone());
        match r.status.as_str() {
            "error" | "denied" => out = ToolOutput::error(r.content.clone()),
            "notDone" => out.is_error = true,
            _ => {}
        }
        out.kind = match r.status.as_str() {
            "error" | "denied" => crate::tool::ResultKind::Error,
            "notDone" => crate::tool::ResultKind::NotDone,
            "shown" => crate::tool::ResultKind::Shown,
            "partial" => crate::tool::ResultKind::Partial,
            "unknownOutcome" => crate::tool::ResultKind::UnknownOutcome,
            "incomplete" => crate::tool::ResultKind::Incomplete,
            _ => crate::tool::ResultKind::Ok,
        };
        Ok(out)
    }
}

/// The recorded answers, in order.
struct ReplayModel {
    answers: Vec<RecResponse>,
    next: AtomicUsize,
    exhausted: AtomicBool,
    declared: Mutex<Vec<Vec<String>>>,
}

#[async_trait]
impl ModelClient for ReplayModel {
    async fn complete(&self, request: ModelRequest, deltas: mpsc::UnboundedSender<ModelDelta>, _cancel: CancellationToken) -> anyhow::Result<ModelResponse> {
        self.declared.lock().unwrap().push(request.tools.iter().map(|t| t.name.clone()).collect());
        let i = self.next.fetch_add(1, Ordering::SeqCst);
        let Some(answer) = self.answers.get(i) else {
            self.exhausted.store(true, Ordering::SeqCst);
            anyhow::bail!("replay: the recording has no answer for request {}", i + 1);
        };
        let _ = deltas.send(ModelDelta::Text(answer.text.clone()));
        Ok(ModelResponse { text: answer.text.clone(), tool_calls: answer.tool_calls.clone(), ..Default::default() })
    }
}

fn contract_of(info: &RecTool) -> ToolContract {
    let schema = json!({"type": "object"});
    let c = ToolContract::read_only(&info.name, "(replayed)", schema);
    if info.read_only {
        return c;
    }
    let c = c.mutating(SideEffect::System, Risk::Medium);
    if info.destructive { c.destructive() } else { c }
}

/// Run `rec` through today's loop (Ask mode, no owner: a card is denied at once and noted).
pub async fn replay(rec: &Recording, opts: ReplayOptions) -> ReplayReport {
    let by_id: Arc<HashMap<String, RecResult>> = Arc::new(rec.steps.iter().flat_map(|s| s.results.iter()).map(|r| (r.id.clone(), r.clone())).collect());
    // The tools: the recording's own list, then any tool a call names that the list lacks (read only).
    let mut infos: Vec<RecTool> = rec.tools.clone();
    for call in rec.steps.iter().flat_map(|s| s.response.tool_calls.iter()) {
        if !infos.iter().any(|t| t.name == call.name) {
            infos.push(RecTool { name: call.name.clone(), read_only: true, destructive: false });
        }
    }
    let mut registry = ToolRegistry::new();
    for real in &opts.real {
        registry.register(real.clone());
    }
    for info in &infos {
        let name_is_real = opts.real.iter().any(|t| t.contract().name == info.name);
        let gone = opts.today.as_ref().is_some_and(|today| !today.contains(&info.name));
        if !name_is_real && !gone {
            registry.register(Arc::new(Stub { contract: contract_of(info), by_id: by_id.clone() }));
        }
    }
    let diff = match &opts.today {
        Some(today) => ToolDiff {
            missing: infos.iter().map(|t| t.name.clone()).filter(|n| !today.contains(n)).collect(),
            added: today.iter().filter(|n| !infos.iter().any(|t| &t.name == *n)).cloned().collect(),
        },
        None => ToolDiff::default(),
    };

    // A folder of its own for the session files; removed when the replay is over.
    let dir = std::env::temp_dir().join(format!("kagent-replay-{}", uuid::Uuid::new_v4().simple()));
    let store = SessionStore::new(&dir).expect("a session store");
    let session = store.create("replay").await.expect("a session").id;
    let (events, _) = broadcast::channel(4096);
    let model = Arc::new(ReplayModel { answers: rec.steps.iter().map(|s| s.response.clone()).collect(), next: AtomicUsize::new(0), exhausted: AtomicBool::new(false), declared: Mutex::new(Vec::new()) });
    let cfg = AgentConfig { model_ref: "replay::recording".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: rec.steps.len().max(4) + 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: model.clone(),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(30)),
        store,
        events: events.clone(),
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    // No owner: every card is denied at once, and noted.
    let asked: Arc<Mutex<Vec<(String, String, String)>>> = Arc::default();
    let mut rx = events.subscribe();
    let (broker, noted) = (agent.broker().clone(), asked.clone());
    let watcher = tokio::spawn(async move {
        while let Ok(ev) = rx.recv().await {
            if let AgentEvent::ApprovalRequested(card) = ev {
                noted.lock().unwrap().push((card.call_id.clone(), card.tool.clone(), card.summary.clone()));
                broker.resolve(&card.request_id, ApprovalDecision::Deny { reason: Some("replay: no owner to answer".into()) }, ApprovalVia::Rule);
            }
        }
    });
    let mut log = events.subscribe();
    let mut status = TurnStatus::Completed;
    let mut answer = String::new();
    for turn in &rec.turns {
        if agent.send(&session, turn.text.clone(), turn.via).await.is_err() {
            status = TurnStatus::Failed;
            break;
        }
        let result = agent.wait_idle(&session).await;
        status = result.status;
        answer = result.text;
        if status != TurnStatus::Completed {
            break;
        }
    }
    // The events of the turns, in order.
    tokio::task::yield_now().await;
    let cards = asked.lock().unwrap().clone();
    // The loop runs the read-only calls of one request together, so their `ToolCallFinished` events come as they finish. The report
    // lists them in the order the model made the calls (the order its results go back to it, agent-loop.md section B): by the
    // position of the call id in the recording; the sort is stable, so a call the recording does not name keeps its place.
    let rank = |id: &str| rec.steps.iter().flat_map(|s| s.response.tool_calls.iter()).position(|c| c.id == id).unwrap_or(usize::MAX);
    let mut finished = Vec::new();
    while let Ok(ev) = log.try_recv() {
        if let AgentEvent::ToolCallFinished { call_id, name, status, output, .. } = ev {
            finished.push((rank(&call_id), CallReport { asked: cards.iter().any(|(id, _, _)| *id == call_id), name, status, output }));
        }
    }
    finished.sort_by_key(|(r, _)| *r);
    let calls: Vec<CallReport> = finished.into_iter().map(|(_, c)| c).collect();
    watcher.abort();
    let _ = std::fs::remove_dir_all(&dir);
    let declared = model.declared.lock().unwrap().clone();
    ReplayReport { calls, asked: cards.into_iter().map(|(_, tool, summary)| (tool, summary)).collect(), answer, requests: declared.len(), declared, diff, exhausted: model.exhausted.load(Ordering::SeqCst), status }
}

/// The call a recording's response makes, for tests that build a recording in code.
pub fn call(id: &str, name: &str, input: Value) -> ToolCall {
    ToolCall { id: id.into(), name: name.into(), input }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::{RecStep, RecTurn};
    use crate::protocol::Via;

    fn rec(tools: Vec<RecTool>, steps: Vec<RecStep>) -> Recording {
        Recording { turns: vec![RecTurn { text: "go".into(), via: Via::Text }], tools, steps, ..Recording::empty() }
    }

    fn step(text: &str, calls: Vec<ToolCall>, results: Vec<RecResult>) -> RecStep {
        RecStep { declared: vec![], messages: vec![], response: RecResponse { text: text.into(), tool_calls: calls }, results }
    }

    fn result(id: &str, name: &str, status: &str, content: &str) -> RecResult {
        RecResult { id: id.into(), name: name.into(), status: status.into(), content: content.into() }
    }

    #[tokio::test]
    async fn a_read_only_call_runs_with_its_recorded_result_and_a_changing_call_is_asked_and_denied() {
        let r = rec(
            vec![RecTool { name: "disk_info".into(), read_only: true, destructive: false }, RecTool { name: "clean".into(), read_only: false, destructive: false }],
            vec![
                step("", vec![call("c1", "disk_info", json!({})), call("c2", "clean", json!({}))], vec![result("c1", "disk_info", "ok", "12G free")]),
                step("all done", vec![], vec![]),
            ],
        );
        let report = replay(&r, ReplayOptions::default()).await;
        assert_eq!(report.ran(), vec!["disk_info"], "{}", report.render());
        assert_eq!(report.calls[0].output, "12G free");
        assert_eq!(report.asked.len(), 1);
        assert_eq!(report.asked[0].0, "clean");
        assert!(report.calls[1].asked && report.refused().is_empty(), "a denied card is asked, not refused: {:?}", report.calls);
        assert_eq!((report.answer.as_str(), report.requests, report.exhausted, report.status), ("all done", 2, false, TurnStatus::Completed));
    }

    /// A real tool that finishes after `wait`, so the first call of a request ends last.
    struct Slow {
        contract: ToolContract,
        wait: Duration,
    }

    #[async_trait]
    impl Tool for Slow {
        fn contract(&self) -> &ToolContract {
            &self.contract
        }

        async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
            tokio::time::sleep(self.wait).await;
            Ok(ToolOutput::ok("slow"))
        }
    }

    #[tokio::test]
    async fn the_calls_of_one_request_are_reported_in_the_order_of_the_calls_whichever_finishes_first() {
        let tools = vec![RecTool { name: "probe_a".into(), read_only: true, destructive: false }, RecTool { name: "probe_b".into(), read_only: true, destructive: false }];
        let r = rec(
            tools,
            vec![
                step("", vec![call("c1", "probe_a", json!({})), call("c2", "probe_b", json!({}))], vec![result("c1", "probe_a", "ok", "a done"), result("c2", "probe_b", "ok", "b done")]),
                step("done", vec![], vec![]),
            ],
        );
        // probe_a is slow: it finishes after probe_b. Its contract is read only, so both run together.
        let slow = Arc::new(Slow { contract: ToolContract::read_only("probe_a", "slow", json!({"type": "object"})), wait: Duration::from_millis(150) });
        let report = replay(&r, ReplayOptions { real: vec![slow], today: None }).await;
        assert_eq!(report.ran(), ["probe_a", "probe_b"], "{}", report.render());
        assert_eq!((report.calls[0].output.as_str(), report.calls[1].output.as_str()), ("slow", "b done"), "each result stays with its own call: {:?}", report.calls);
    }

    #[tokio::test]
    async fn a_tool_that_is_gone_is_a_line_of_the_diff_and_a_recording_with_too_few_answers_is_exhausted() {
        let r = rec(vec![RecTool { name: "old_tool".into(), read_only: true, destructive: false }], vec![step("", vec![call("c1", "old_tool", json!({}))], vec![result("c1", "old_tool", "ok", "x")])]);
        let report = replay(&r, ReplayOptions { real: vec![], today: Some(vec!["new_tool".into()]) }).await;
        assert_eq!(report.diff, ToolDiff { missing: vec!["old_tool".into()], added: vec!["new_tool".into()] });
        assert!(report.ran().is_empty() && report.refused()[0].1.starts_with("unknown tool"), "{}", report.render());
        assert!(report.exhausted, "after the unknown tool the loop asked again and the recording had no answer");
        assert!(report.render().contains("diff: the recording used old_tool"), "{}", report.render());
    }

    #[test]
    fn the_empty_recording_has_nothing_to_run() {
        let r = Recording::empty();
        assert!(r.steps.is_empty() && r.turns.is_empty());
    }
}
