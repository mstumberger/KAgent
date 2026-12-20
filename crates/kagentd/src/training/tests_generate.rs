//! Generation against a scripted teacher (training.md section 5): valid and invalid answers, a provider that asks to wait, each cap of
//! the budget, no request once paused, and a resumed run that does not ask again.

use std::sync::atomic::Ordering;
use std::time::Duration;

use kagent_core::model::{ModelRequest, ModelResponse};
use kagent_core::protocol::{ToolCall, Usage};
use serde_json::{json, Value};

use super::budget::Pricing;
use super::tests::{local_teacher, rig_with, Rig, Scripted};
use super::types::tests::test_config;
use super::types::{BudgetConfig, RunConfig, RunState, Sample, Stage};
use super::*;

/// The number a request asks for (`Variation: N` of its prompt): a sample's text depends on it, so samples differ.
fn variation(req: &ModelRequest) -> u32 {
    let text = req.messages.last().map(|m| m.content.clone()).unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("Variation: ")).and_then(|n| n.trim().parse().ok()).unwrap_or(0)
}

fn sample_json(n: u32) -> Value {
    json!({
        "instruction": format!("Task number {n}: write fn double(x: i32) -> i32 that doubles its argument."),
        "solution": "pub fn double(x: i32) -> i32 { x * 2 }",
        "explanation": "A plain multiplication; the trap is overflow, which wraps in release builds.",
        "tests": "#[cfg(test)] mod tests { use super::*; #[test] fn t() { assert_eq!(double(2), 4); } }"
    })
}

pub(crate) fn answer(n: u32, cost: Option<f64>) -> ModelResponse {
    ModelResponse { tool_calls: vec![ToolCall { id: "c".into(), name: prompts::TOOL_NAME.into(), input: sample_json(n) }], usage: Usage { input_tokens: 100, output_tokens: 200, cost, ..Default::default() }, ..Default::default() }
}

fn text_answer(text: &str) -> ModelResponse {
    ModelResponse { text: text.into(), ..Default::default() }
}

fn config(samples: u32) -> RunConfig {
    RunConfig { budget: BudgetConfig { samples, max_usd: None, max_requests: None, requests_per_minute: 600, concurrency: 1 }, ..test_config() }
}

fn rig_stopping(f: impl Fn(u32, &ModelRequest) -> anyhow::Result<ModelResponse> + Send + Sync + 'static, info: teacher::TeacherInfo) -> Rig {
    let r = rig_with(Scripted::new(f), info);
    *r.t.stop_after.lock().unwrap() = Some(Stage::Generating);
    r
}

fn samples_of(r: &Rig, id: &str) -> Vec<Sample> {
    r.t.store.read_lines(id, "samples.jsonl")
}

#[tokio::test]
async fn samples_come_from_tool_calls_and_the_run_moves_on_at_its_target() {
    let r = rig_stopping(|_, req| Ok(answer(variation(req), None)), local_teacher());
    let s = r.t.start(config(14)).unwrap();
    r.t.wait_idle().await;
    let state = r.t.state(&s.id).unwrap();
    assert_eq!((state.state, state.stage), (RunState::Paused, Some(Stage::Validating)), "generation ended, validation is next");
    assert_eq!(state.pause.unwrap().message, "the test stops here");
    let samples = samples_of(&r, &s.id);
    assert_eq!(samples.len(), 14);
    assert_eq!((state.counts.generated, state.counts.requests), (14, 14));
    assert_eq!(state.counts.heldout + state.counts.train, 14);
    assert_eq!(state.counts.heldout as usize, samples.iter().filter(|s| s.cell.heldout).count());
    assert!(state.counts.heldout >= 1 && state.counts.train >= 10);
    let first = &r.teacher.seen.lock().unwrap()[0];
    assert_eq!(first.tools.len(), 1, "a model with tools gets the emit_sample tool");
    assert!(first.system.contains("training data") && first.options.max_output_tokens == Some(budget::OUTPUT_CAP));
    let plan: Vec<types::Cell> = serde_json::from_str(&std::fs::read_to_string(r.t.store.file(&s.id, "plan.json")).unwrap()).unwrap();
    assert_eq!(plan.len(), 14);
    assert!(samples.iter().all(|s| plan.contains(&s.cell)), "every sample is a cell of the plan");
}

#[tokio::test]
async fn a_model_without_tools_answers_in_json_and_a_bad_answer_gets_one_repair() {
    let info = teacher::TeacherInfo { tools: false, ..local_teacher() };
    let r = rig_stopping(
        |n, req| {
            let v = variation(req);
            match n {
                1 => Ok(text_answer("Sure! {\"instruction\": broken")), // not json: repaired by call 2
                2 => Ok(text_answer(&format!("```json\n{}\n```", sample_json(v)))),
                3 => Ok(text_answer("")),   // nothing: repaired by call 4, which is also nothing: dropped as no-answer
                4 => Ok(text_answer("")),
                5 => Ok(text_answer("I cannot help with that.")), // refused: no repair
                _ => Ok(text_answer(&sample_json(v).to_string())),
            }
        },
        info,
    );
    let s = r.t.start(config(10)).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&s.id).unwrap();
    assert_eq!(st.counts.generated, 10);
    assert_eq!(st.counts.dropped.get("no-answer"), Some(&1));
    assert_eq!(st.counts.dropped.get("refused"), Some(&1));
    assert_eq!(st.counts.dropped.len(), 2, "{:?}", st.counts.dropped);
    let seen = r.teacher.seen.lock().unwrap();
    assert!(seen[0].tools.is_empty() && seen[0].messages[0].content.contains("one JSON object"));
    assert_eq!(seen[1].messages.len(), 3, "the repair shows the model its answer and the problem");
    assert!(seen[1].messages[2].content.contains("not valid JSON"));
    assert_eq!(st.counts.requests, r.teacher.count(), "every request, the repair included, is counted");
}

#[tokio::test]
async fn a_sample_that_fails_the_schema_or_repeats_an_instruction_is_dropped_and_counted() {
    let r = rig_stopping(
        |n, req| {
            let v = variation(req);
            if n <= 2 {
                let mut bad = sample_json(v);
                bad["solution"] = json!("```rust\nfn x() {}\n```"); // a fence: schema, twice (the repair is no better)
                return Ok(ModelResponse { tool_calls: vec![ToolCall { id: "c".into(), name: prompts::TOOL_NAME.into(), input: bad }], ..Default::default() });
            }
            if n == 3 || n == 4 {
                return Ok(answer(999, None)); // the same instruction twice: one is a duplicate
            }
            Ok(answer(v, None))
        },
        local_teacher(),
    );
    let s = r.t.start(config(10)).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&s.id).unwrap();
    assert_eq!(st.counts.dropped.get("schema"), Some(&1));
    assert_eq!(st.counts.dropped.get("duplicate"), Some(&1));
    let samples = samples_of(&r, &s.id);
    assert_eq!(samples.len(), 10);
    let hashes: std::collections::HashSet<&String> = samples.iter().map(|s| &s.hash).collect();
    assert_eq!(hashes.len(), 10, "no two samples share a hash of the instruction");
}

#[tokio::test]
async fn a_provider_that_asks_to_wait_is_waited_for_then_the_request_goes_again() {
    let started = std::time::Instant::now();
    let r = rig_stopping(
        |n, req| if n == 1 { anyhow::bail!("provider error 429: slow down, retry in 0.4s") } else { Ok(answer(variation(req), None)) },
        local_teacher(),
    );
    let s = r.t.start(config(10)).unwrap();
    r.t.wait_idle().await;
    assert_eq!(samples_of(&r, &s.id).len(), 10);
    assert!(started.elapsed() >= Duration::from_millis(400), "no request started before the asked delay");
    assert_eq!(r.t.state(&s.id).unwrap().counts.requests, 11, "the failed request counts, it was sent");
}

#[tokio::test]
async fn the_dollar_cap_pauses_the_run_and_a_paused_run_sends_nothing_more() {
    let info = teacher::TeacherInfo { local: false, on_this_machine: false, pricing: Pricing { local: false, per_million: Some((1.0, 1.0)) }, ..local_teacher() };
    let r = rig_stopping(|_, req| Ok(answer(variation(req), Some(0.4))), info);
    let mut c = config(50);
    c.budget.max_usd = Some(1.0);
    let s = r.t.start(c).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&s.id).unwrap();
    assert_eq!((st.state, st.pause.as_ref().unwrap().kind.as_str()), (RunState::Paused, "budget-dollars"));
    assert_eq!(r.teacher.count(), 3, "0.4 + 0.4 + 0.4: the fourth would cross the cap and was never sent");
    assert!((st.spend.usd - 1.2).abs() < 1e-9 && st.counts.generated == 3);
    // Resume without raising the cap: it pauses again at once and the teacher is not called.
    r.t.resume(&s.id, None).unwrap();
    r.t.wait_idle().await;
    assert_eq!(r.teacher.count(), 3);
    assert_eq!(r.t.state(&s.id).unwrap().pause.unwrap().kind, "budget-dollars");
    // With a larger cap it goes on and counts what was spent.
    let mut b = config(50).budget;
    b.max_usd = Some(2.0);
    r.t.resume(&s.id, Some(b)).unwrap();
    r.t.wait_idle().await;
    assert_eq!(r.teacher.count(), 5);
    assert!((r.t.state(&s.id).unwrap().spend.usd - 2.0).abs() < 1e-9);
}

#[tokio::test]
async fn the_request_cap_pauses_the_run_exactly_there_and_a_resume_continues_without_asking_again() {
    let r = rig_stopping(|_, req| Ok(answer(variation(req), None)), local_teacher());
    let mut c = config(10);
    c.budget.max_requests = Some(4);
    let s = r.t.start(c).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&s.id).unwrap();
    assert_eq!((st.pause.as_ref().unwrap().kind.as_str(), r.teacher.count(), st.counts.generated), ("budget-requests", 4, 4));
    let mut b = config(10).budget;
    b.max_requests = Some(100);
    r.t.resume(&s.id, Some(b)).unwrap();
    r.t.wait_idle().await;
    assert_eq!(r.teacher.count(), 10, "six more, none of the first four again");
    let st = r.t.state(&s.id).unwrap();
    assert_eq!((st.counts.generated, st.counts.requests), (10, 10));
    let samples = samples_of(&r, &s.id);
    let mut idx: Vec<u32> = samples.iter().map(|s| s.cell.index).collect();
    idx.sort();
    idx.dedup();
    assert_eq!(idx.len(), 10, "ten different cells");
}

#[tokio::test]
async fn a_teacher_whose_answers_are_all_dropped_stops_at_the_implicit_cap() {
    let r = rig_stopping(|_, _| Ok(text_answer("no")), local_teacher());
    let s = r.t.start(config(10)).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&s.id).unwrap();
    assert_eq!(st.pause.unwrap().kind, "budget-requests");
    assert_eq!(r.teacher.count(), 40, "3 x 10 + 10");
    assert_eq!(st.counts.generated, 0);
}

#[tokio::test]
async fn the_rate_per_minute_holds_requests_back_and_a_pause_ends_the_wait() {
    let r = rig_stopping(|_, req| Ok(answer(variation(req), None)), local_teacher());
    let mut c = config(10);
    c.budget.requests_per_minute = 2;
    let s = r.t.start(c).unwrap();
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(r.teacher.count(), 2, "the third waits for the minute");
    assert_eq!(r.t.state(&s.id).unwrap().state, RunState::Generating);
    r.t.pause(&s.id).unwrap();
    r.t.wait_idle().await;
    assert_eq!((r.teacher.count(), r.t.state(&s.id).unwrap().pause.unwrap().kind), (2, "owner".into()));
}

#[tokio::test]
async fn one_run_at_a_time_and_a_pause_sends_no_new_request_while_one_is_in_flight() {
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let r = rig_with(Scripted::new(|_, req| Ok(answer(variation(req), None))), local_teacher());
    *r.teacher.hold.lock().unwrap() = Some(gate.clone());
    *r.t.stop_after.lock().unwrap() = Some(Stage::Generating);
    let first = r.t.start(config(10)).unwrap();
    while r.teacher.count() < 1 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(matches!(r.t.start(config(10)), Err(crate::local_models::pull::Refusal::Conflict(_))), "one at a time");
    assert!(r.t.resume(&first.id, None).is_err());
    r.t.pause(&first.id).unwrap();
    gate.add_permits(1);
    r.t.wait_idle().await;
    assert_eq!(r.teacher.calls.load(Ordering::SeqCst), 1, "what was in flight ended, nothing else was sent");
    let st = r.t.state(&first.id).unwrap();
    assert_eq!((st.state, st.pause.unwrap().kind), (RunState::Paused, "owner".into()));
    // A new run may start now, and the paused one is resumed later.
    assert!(r.t.start(config(10)).is_ok());
}

#[tokio::test]
async fn a_hosted_teacher_needs_a_cap_and_a_price_for_dollars_before_the_run_is_made() {
    let r = rig_with(Scripted::new(|_, _| anyhow::bail!("never called")), teacher::TeacherInfo { local: false, on_this_machine: false, pricing: Pricing { local: false, per_million: None }, ..local_teacher() });
    let mut c = config(10);
    assert!(matches!(r.t.start(c.clone()), Err(crate::local_models::pull::Refusal::Invalid(m)) if m.contains("needs a cap")));
    c.budget.max_usd = Some(2.0);
    assert!(matches!(r.t.start(c.clone()), Err(crate::local_models::pull::Refusal::Invalid(m)) if m.contains("no listed price")));
    c.budget.max_usd = None;
    c.budget.max_requests = Some(5);
    assert!(r.t.start(c).is_ok(), "a request cap is enough without a price");
    r.t.wait_idle().await;
    assert!(r.t.store.ids().len() == 1, "the refused ones made no folder");
}
