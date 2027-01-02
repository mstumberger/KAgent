//! A card whose call ends without the owner (secret-request.md section 3): the wait of the card ends the call, not the agent's clock, and a
//! call that is dropped takes its card down with it.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentConfig, AgentDeps};
use kagent_core::model::{ModelClient, ModelDelta, ModelRequest, ModelResponse};
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall};
use kagent_core::tool::{Tool, ToolRegistry};
use serde_json::json;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::tests::{bench, bench_waiting, card, ctx, VALUE};
use super::tool::NOT_GIVEN;
use super::{NO_CARD, WAIT};

struct NoModel;

#[async_trait]
impl ModelClient for NoModel {
    async fn complete(&self, _r: ModelRequest, _d: mpsc::UnboundedSender<ModelDelta>, _c: CancellationToken) -> anyhow::Result<ModelResponse> {
        panic!("a model request");
    }
}

/// The states of the cards that were sent, in order.
fn states(events: &mut broadcast::Receiver<AgentEvent>) -> Vec<String> {
    let mut all = Vec::new();
    while let Ok(ev) = events.try_recv() {
        if let AgentEvent::SecretRequest { state, .. } = ev {
            all.push(state);
        }
    }
    all
}

/// Through the agent, as a model's call goes, with the wait the daemon has: five minutes pass on a clock that does not wait.
#[tokio::test(start_paused = true)]
async fn a_card_nobody_answers_is_ended_by_its_own_wait_and_not_by_the_limit_of_a_call() {
    let mut b = bench_waiting(false, WAIT).await;
    let mut registry = ToolRegistry::new();
    registry.register(Arc::new(super::tool::SecretRequestTool::new(b.requests.clone(), b.sessions.clone())));
    let (events, _) = broadcast::channel(16);
    let cfg = AgentConfig { model_ref: "p::m".into(), system_prompt: Default::default(), session_prompt: Default::default(), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None };
    let agent = Agent::new(AgentDeps {
        services: None,
        hooks: None,
        audit: None,
        model: Arc::new(NoModel),
        tools: Arc::new(registry),
        permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
        broker: PermissionBroker::new(events.clone(), Duration::from_secs(5)),
        store: b.sessions.clone(),
        events,
        config: Arc::new(move |_| cfg.clone()),
        on_rules_changed: None,
    });
    // A limit the model names does not shorten the wait for the owner.
    let call = ToolCall { id: "c".into(), name: "secret_request".into(), input: json!({"name": "shop-api", "reason": "to read the orders"}) };
    let started = tokio::time::Instant::now();
    let (msg, _) = agent.execute_call(&b.chat, "turn-1", &call, &CancellationToken::new(), Default::default()).await;
    assert_eq!((msg.content.as_str(), msg.is_error), (NOT_GIVEN, true));
    assert!(started.elapsed() >= WAIT, "{:?}", started.elapsed());
    assert_eq!(states(&mut b.events), ["asked", "closed"]);
    assert!(b.requests.pending().is_empty());
}

#[tokio::test]
async fn a_call_that_is_dropped_takes_its_card_down_and_a_value_typed_after_that_is_refused() {
    let mut b = bench_waiting(false, Duration::from_secs(60)).await;
    let asked = b.tool.call(json!({"name": "shop-api", "reason": "to read the orders"}), ctx(&b.chat));
    tokio::pin!(asked);
    // The card is up, and then the call is dropped as the agent drops one at its limit or at a stop.
    let (id, _) = tokio::select! {
        _ = &mut asked => panic!("nobody answered"),
        seen = card(&mut b.events) => seen,
    };
    assert_eq!(b.requests.pending().len(), 1);
    // Dropped in place: the future is replaced by one that holds nothing.
    asked.set(b.tool.call(json!({}), ctx(&b.chat)));
    // A window that opens now gets no card, the open one is told to close it, and what the owner types is not taken.
    assert!(b.requests.pending().is_empty());
    assert_eq!(states(&mut b.events), ["closed"]);
    assert_eq!(b.requests.answer(&id, VALUE.as_bytes()), Err(NO_CARD));
    assert_eq!(b.requests.dismiss(&id), Err(NO_CARD));
    assert!(b.vault.kept.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_limit_of_the_call_is_above_the_wait_for_the_owner_whatever_the_model_names() {
    let b = bench(false).await;
    let a = b.tool.assess(&json!({"name": "shop-api", "reason": "r", "timeout_ms": 1}));
    assert_eq!(a.timeout_ms, Some(30_300));
    assert!(super::tool::limit_ms(WAIT) > u64::try_from(WAIT.as_millis()).unwrap());
}

#[test]
fn a_cut_inside_a_character_of_the_value_still_masks_the_piece() {
    use super::run::masked;
    let (value, mark) = ("geheim-\u{17e}-made-up-\u{f6}-4471", "[secret:shop-api]");
    // The output was kept from its end and the cut went through the two bytes of a letter: what is left of it reads as a broken one.
    let bytes = value.as_bytes();
    let from = value.find('\u{17e}').unwrap() + 1;
    let tail = String::from_utf8_lossy(&bytes[from..]).into_owned();
    assert!(tail.starts_with('\u{FFFD}'));
    assert_eq!(masked(&format!("{tail} and more"), "shop-api", value), format!("{mark} and more"));
    // Or it was kept from its start and ends inside a letter.
    let to = value.find('\u{f6}').unwrap() + 1;
    let head = String::from_utf8_lossy(&bytes[..to]).into_owned();
    assert!(head.ends_with('\u{FFFD}'));
    assert_eq!(masked(&format!("token={head}"), "shop-api", value), format!("token={mark}"));
    // A broken character with nothing of the value after it is left as it is.
    assert_eq!(masked("\u{FFFD} other text", "shop-api", value), "\u{FFFD} other text");
}
