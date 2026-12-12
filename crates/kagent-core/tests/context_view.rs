//! context.md section 2 in the loop, with the scripted model: every answered request sends `contextUsage` with the provider's
//! count, the conversation's totals grow and are saved with the meta, and the kept view is what `context_usage` answers until a
//! compaction drops it.

mod common;
use common::*;

use std::sync::{Arc, Mutex};

use kagent_core::model::ModelResponse;
use kagent_core::protocol::{AgentEvent, Usage, Via};

fn usage(input: u64, cached: u64, output: u64, reasoning: u64) -> Usage {
    Usage { input_tokens: input, cache_read_tokens: cached, output_tokens: output, reasoning_tokens: reasoning, ..Default::default() }
}

#[tokio::test]
async fn every_answered_request_sends_the_view_and_the_totals_are_kept() {
    let script = vec![
        ModelResponse { tool_calls: vec![call("c1", "probe_a")], usage: usage(1_200, 1_000, 30, 0), ..Default::default() },
        ModelResponse { text: "done".into(), usage: usage(1_300, 1_200, 10, 4), ..Default::default() },
    ];
    let mut cfg = config();
    cfg.context_tokens = 200_000;
    cfg.system_prompt = "You are KAgent.".into();
    let mut r = rig_with(ScriptedModel::new(script), Arc::new(Mutex::new(Spans::default())), cfg).await;
    r.agent.send(&r.session, "look around".into(), Via::Text).await.unwrap();
    let first = wait_event(&mut r.events, 10, |e| matches!(e, AgentEvent::ContextUsage { .. })).await;
    let second = wait_event(&mut r.events, 10, |e| matches!(e, AgentEvent::ContextUsage { .. })).await;
    r.agent.wait_idle(&r.session).await;

    let (AgentEvent::ContextUsage { usage: first, .. }, AgentEvent::ContextUsage { session_id, usage: second }) = (first, second) else { unreachable!() };
    assert_eq!(session_id, r.session);
    assert!(first.measured && first.used == 1_200 && first.messages == 1, "the first request: the owner's message only");
    assert_eq!((second.used, second.window, second.compact_at, second.messages), (1_300, 200_000, 160_000, 3), "the provider's count, the window, where it compacts, the call and its result");
    assert_eq!(second.parts.iter().map(|p| p.tokens).sum::<u64>(), 1_300, "the parts add up to the count");
    let ids: Vec<&str> = second.parts.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["system", "tools", "messages", "toolIo"], "{ids:?}");
    let last = second.last.unwrap();
    assert_eq!((last.input, last.cached, last.output, last.reasoning), (1_300, 1_200, 10, 4));
    let t = &second.total;
    assert_eq!((t.requests, t.input, t.cached, t.output, t.reasoning, t.cost_usd), (2, 2_500, 2_200, 40, 4, None), "the conversation's sums");

    // Saved with the meta at the end of the turn, so a restart keeps them; the kept view is what the route answers.
    assert_eq!(r.store.meta(&r.session).await.unwrap().tokens.unwrap().requests, 2);
    let view = r.agent.context_usage(&r.session).await.unwrap();
    assert!(view.measured && view.used == 1_300 && view.total.input == 2_500, "{view:?}");
}

#[tokio::test]
async fn a_compaction_drops_the_kept_view_and_the_next_one_is_an_estimate() {
    let script = vec![
        ModelResponse { text: "one".into(), usage: usage(900, 0, 5, 0), ..Default::default() },
        ModelResponse { text: "two".into(), usage: usage(950, 0, 5, 0), ..Default::default() },
        ModelResponse { text: "SUMMARY of one and two".into(), ..Default::default() },
    ];
    let mut cfg = config();
    cfg.context_tokens = 100_000;
    let r = rig_with(ScriptedModel::new(script), Arc::new(Mutex::new(Spans::default())), cfg).await;
    for text in ["first", "second"] {
        r.agent.send(&r.session, text.into(), Via::Text).await.unwrap();
        r.agent.wait_idle(&r.session).await;
    }
    assert!(r.agent.context_usage(&r.session).await.unwrap().measured);
    r.agent.compact(&r.session).await.unwrap();
    let view = r.agent.context_usage(&r.session).await.unwrap();
    assert!(!view.measured && view.last.is_none(), "after a compaction: an estimate of the next request");
    assert!(view.parts.iter().any(|p| p.id == "summary" && p.chars > 0), "it carries the summary: {:?}", view.parts);
    assert_eq!(view.total.requests, 2, "the totals are the conversation's, the summary request is not one of its turns");
}
