//! The time note of a local model is said at a turn's start only; every other model keeps the 15-minute repeat (local-models.md section 13E.2b).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Local, TimeZone};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::{Agent, AgentConfig, AgentDeps};
use crate::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use crate::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use crate::session::SessionStore;
use crate::tool::ToolRegistry;

struct NoModel;

#[async_trait]
impl ModelClient for NoModel {
    async fn complete(&self, _r: ModelRequest, _d: mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        anyhow::bail!("no model in this test")
    }
}

fn agent(dir: &std::path::Path, with_check: bool) -> Arc<Agent> {
    let (events, _) = broadcast::channel(8);
    let cfg = AgentConfig { model_ref: "x::y".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: crate::tool::PrivilegeMethod::None, context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(NoModel),
        tools: Arc::new(ToolRegistry::new()),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: SessionStore::new(dir).unwrap(),
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    agent.set_clock_notes(true);
    if with_check {
        agent.set_local_check(Arc::new(|model_ref: &str| model_ref.starts_with("local::")));
    }
    agent
}

fn at(minute: u32) -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap() + chrono::Duration::minutes(minute as i64)
}

/// How many time notes a run of requests carries: `(minute, first request of a turn)` for each request, on one session.
fn notes_of(agent: &Agent, model_ref: &str, requests: &[(u32, bool)]) -> usize {
    let mut count = 0;
    for &(minute, turn_start) in requests {
        agent.clock_check("s", at(minute), turn_start, model_ref);
        count += agent.notes.drain("s").iter().filter(|m| m.content.contains("Local time now")).count();
    }
    count
}

#[test]
fn a_local_model_has_one_time_note_in_a_twenty_minute_turn_and_a_cloud_model_two() {
    let dir = tempfile::tempdir().unwrap();
    // One turn of five requests over 20 minutes: the first at minute 0, the others between tool steps.
    let turn = [(0, true), (4, false), (9, false), (16, false), (20, false)];
    assert_eq!(notes_of(&agent(dir.path(), true), "local::m", &turn), 1, "a local model: the turn's start only");
    assert_eq!(notes_of(&agent(dir.path(), true), "cloud::m", &turn), 2, "any other model: the start and the repeat after 15 minutes, as before");
    assert_eq!(notes_of(&agent(dir.path(), true), "local::m", &[(0, true), (30, false), (61, false)]), 2, "a local turn that runs an hour hears the time again");
    // The next turn of a local model gets its own note.
    assert_eq!(notes_of(&agent(dir.path(), true), "local::m", &[(0, true), (5, false), (30, true), (31, false)]), 2);
}

#[test]
fn without_a_check_no_model_is_local() {
    let dir = tempfile::tempdir().unwrap();
    let a = agent(dir.path(), false);
    assert_eq!(notes_of(&a, "local::m", &[(0, true), (20, false)]), 2);
}
