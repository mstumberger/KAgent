//! The generation stage (training.md section 5): cells from the sampler become requests to the teacher, within the budget; the answers
//! become samples. Resumable: a cell that has a line in `attempts.jsonl` is not asked again.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kagent_core::model::{ModelOptions, ModelRequest};
use kagent_core::protocol::Message;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use super::budget::{retry_delay, Admit, Gate, OUTPUT_CAP};
use super::driver::StageEnd;
use super::prompts::{self, Drop};
use super::taxonomy::{instruction_hash, Taxonomy};
use super::teacher::TeacherInfo;
use super::types::{Cell, Pause, Sample};
use super::{Live, Training};

/// A line of `attempts.jsonl`: a cell that was asked, and what came of it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attempt {
    index: u32,
    /// `kept` or the reason it was dropped.
    outcome: String,
}

struct Ctx {
    id: String,
    hub: Arc<Training>,
    live: Arc<Live>,
    gate: Gate,
    info: TeacherInfo,
    tax: Taxonomy,
}

enum Result_ {
    Kept(prompts::Draft),
    Dropped(String),
    /// Nothing was asked: the gate is paused or the run was halted.
    Stopped,
}

/// The tokens a request holds, roughly (three characters a token: an over-estimate for code).
fn tokens_of(system: &str, messages: &[Message]) -> u64 {
    ((system.len() + messages.iter().map(|m| m.content.len()).sum::<usize>()) / 3) as u64 + 50
}

enum Failure {
    Stopped,
    Failed(String),
}

async fn request(ctx: &Ctx, messages: &[Message], with_tools: bool) -> Result<kagent_core::model::ModelResponse, Failure> {
    let mut last = String::new();
    for _attempt in 0..3 {
        let ticket = loop {
            if ctx.live.halt.is_cancelled() {
                return Err(Failure::Stopped);
            }
            match ctx.gate.admit(Instant::now(), tokens_of(prompts::SYSTEM, messages)) {
                Admit::Go(t) => break t,
                Admit::Paused(p) => {
                    ctx.hub.store.log(&ctx.id, &format!("no more requests: {}", p.message));
                    return Err(Failure::Stopped);
                }
                Admit::Wait(d) => {
                    tokio::select! {
                        _ = tokio::time::sleep(d.min(Duration::from_secs(5))) => {}
                        _ = ctx.live.halt.cancelled() => return Err(Failure::Stopped),
                    }
                }
            }
        };
        let req = ModelRequest {
            model_ref: ctx.info.model_ref.clone(),
            system: prompts::SYSTEM.to_string(),
            messages: messages.to_vec(),
            tools: if with_tools { vec![prompts::tool_spec()] } else { Vec::new() },
            options: ModelOptions { max_output_tokens: Some(OUTPUT_CAP), keep_alive: Some("30s".into()), ..Default::default() },
            layout: Default::default(),
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        match ctx.hub.client.complete(req, tx, ctx.live.kill.child_token()).await {
            Ok(resp) => {
                let cost = resp.usage.cost.or_else(|| ctx.info.pricing.cost_of(resp.usage.input_tokens, resp.usage.output_tokens));
                ctx.gate.settle(ticket, cost);
                return Ok(resp);
            }
            Err(e) => {
                ctx.gate.release(ticket);
                last = format!("{e:#}");
                if ctx.live.kill.is_cancelled() || last.contains("cancelled") {
                    return Err(Failure::Stopped);
                }
                match retry_delay(&last) {
                    Some(d) => ctx.gate.delay_until(Instant::now() + d),
                    None if last.contains("429") || last.to_lowercase().contains("rate limit") => ctx.gate.delay_until(Instant::now() + Duration::from_secs(5)),
                    None => break,
                }
            }
        }
    }
    Err(Failure::Failed(last))
}

async fn one(ctx: Arc<Ctx>, cell: Cell) -> Result_ {
    let with_tools = ctx.info.tools;
    let first = Message::user(prompts::user_prompt(&cell, &ctx.tax, cell.index, with_tools));
    let resp = match request(&ctx, std::slice::from_ref(&first), with_tools).await {
        Ok(r) => r,
        Err(Failure::Stopped) => return Result_::Stopped,
        Err(Failure::Failed(m)) => {
            ctx.hub.store.log(&ctx.id, &format!("cell {}: {m}", cell.index));
            return Result_::Dropped("error".into());
        }
    };
    let problem = match prompts::read_answer(&resp.text, &resp.tool_calls) {
        Ok(d) => return Result_::Kept(d),
        Err(Drop::Refused) => return Result_::Dropped("refused".into()),
        Err(d) => d,
    };
    // One repair pass: the model sees its own answer and what was wrong with it.
    let shown = resp.tool_calls.first().map(|c| c.input.to_string()).unwrap_or_else(|| resp.text.clone());
    let again = [first, Message::assistant(shown.clone(), Vec::new()), Message::user(prompts::repair_prompt(&shown, &problem.problem()))];
    match request(&ctx, &again, false).await {
        Ok(r) => match prompts::read_answer(&r.text, &r.tool_calls) {
            Ok(d) => Result_::Kept(d),
            Err(d) => Result_::Dropped(d.reason().into()),
        },
        Err(Failure::Stopped) => Result_::Stopped,
        Err(Failure::Failed(_)) => Result_::Dropped("error".into()),
    }
}

pub(super) async fn run(hub: &Arc<Training>, live: &Arc<Live>, id: &str) -> StageEnd {
    let Some(config) = hub.store.config(id) else { return StageEnd::Fail("the run has no config".into()) };
    let Some(tax) = super::taxonomy::shipped(&config.language) else { return StageEnd::Fail("no taxonomy".into()) };
    let info = match (hub.teachers)(&config.teacher) {
        Ok(i) => i,
        Err(e) => return StageEnd::Fail(format!("the teacher cannot be used: {e}")),
    };
    if let Err(e) = super::budget::check_config(&config.budget, &info.pricing) {
        return StageEnd::Fail(e);
    }
    let state = hub.state(id).unwrap_or_else(|| unreachable!("a run being driven has a state"));
    let gate = Gate::new(config.budget.clone(), info.pricing, state.counts.requests, state.spend.usd);
    let target = config.budget.samples;
    let samples: Vec<Sample> = hub.store.read_lines(id, "samples.jsonl");
    let attempts: Vec<Attempt> = hub.store.read_lines(id, "attempts.jsonl");
    let mut seen: HashSet<String> = samples.iter().map(|s| s.hash.clone()).collect();
    let attempted: HashSet<u32> = attempts.iter().map(|a| a.index).collect();
    let mut kept = samples.len() as u32;
    let ctx = Arc::new(Ctx { id: id.to_string(), hub: hub.clone(), live: live.clone(), gate, info, tax });
    let mut cells = ctx.tax.sample(target.saturating_mul(3).saturating_add(10), config.seed).into_iter().filter(|c| !attempted.contains(&c.index));
    let mut set: JoinSet<(Cell, Result_)> = JoinSet::new();
    let concurrency = config.budget.concurrency as usize;
    loop {
        while !live.halt.is_cancelled() && ctx.gate.paused().is_none() && set.len() < concurrency && kept + (set.len() as u32) < target {
            let Some(cell) = cells.next() else { break };
            let (c, cell_for_task) = (ctx.clone(), cell.clone());
            set.spawn(async move { (cell_for_task, one(c, cell).await) });
        }
        if set.is_empty() {
            break;
        }
        let joined = tokio::select! {
            r = set.join_next() => r,
            _ = live.kill.cancelled() => { set.abort_all(); None }
        };
        let Some(Ok((cell, result))) = joined else {
            if live.kill.is_cancelled() {
                break;
            }
            continue;
        };
        let outcome = match result {
            Result_::Stopped => continue,
            Result_::Dropped(reason) => reason,
            Result_::Kept(d) => {
                let hash = instruction_hash(&d.instruction);
                if seen.insert(hash.clone()) {
                    let sample = Sample { id: format!("s{:05}", cell.index), cell: cell.clone(), instruction: d.instruction, solution: d.solution, explanation: d.explanation, tests: d.tests, hash, source: String::new() };
                    let _ = hub.store.append(id, "samples.jsonl", &sample);
                    kept += 1;
                    "kept".to_string()
                } else {
                    "duplicate".to_string()
                }
            }
        };
        let _ = hub.store.append(id, "attempts.jsonl", &Attempt { index: cell.index, outcome: outcome.clone() });
        let (spent, unpriced) = ctx.gate.spent();
        hub.update(id, |s| {
            s.counts.requests = ctx.gate.requests();
            s.spend.usd = spent;
            s.spend.unpriced = unpriced;
            if outcome == "kept" {
                s.counts.generated += 1;
                if cell.heldout {
                    s.counts.heldout += 1;
                } else {
                    s.counts.train += 1;
                }
            } else {
                *s.counts.dropped.entry(outcome.clone()).or_default() += 1;
            }
        });
    }
    let (spent, unpriced) = ctx.gate.spent();
    hub.update(id, |s| {
        s.counts.requests = ctx.gate.requests();
        s.spend.usd = spent;
        s.spend.unpriced = unpriced;
    });
    if live.halt.is_cancelled() {
        return StageEnd::Halt;
    }
    if kept >= target {
        return StageEnd::Done;
    }
    match ctx.gate.paused() {
        Some(Pause { kind, message }) => StageEnd::Pause(Pause::new(&kind, message)),
        None => StageEnd::Fail("the plan ran out of cells before the samples were all kept".into()),
    }
}
