//! The generation stage (training.md section 5): cells from the sampler become requests to the teacher, within the budget; the answers
//! become samples. Resumable: a cell that has a line in `attempts.jsonl` is not asked again.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kagent_core::model::{ModelOptions, ModelRequest, CALL_PROJECT};
use kagent_core::protocol::Message;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use super::budget::{retry_delay, Admit, Gate, OUTPUT_CAP};
use super::code_source::Excerpt;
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
    /// The excerpts of the owner's code (`code.jsonl`) and the share of the train cells that carry one (training.md section 18.3).
    excerpts: Vec<Excerpt>,
    code_share: u32,
}

enum Result_ {
    /// A sample, and whether its prompt carried an excerpt.
    Kept(prompts::Draft, bool),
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
    /// A check of an excerpt failed just before the send: nothing was sent.
    Refused(String),
}

/// A request to the teacher. One that carries an excerpt is checked again just before it is sent (and before the gate counts it), and
/// carries the excerpt's folder as its project, so the provider layer applies that folder's rule too; any other carries no project.
async fn request(ctx: &Ctx, messages: &[Message], with_tools: bool, code: Option<&Excerpt>) -> Result<kagent_core::model::ModelResponse, Failure> {
    let mut last = String::new();
    for _attempt in 0..3 {
        if let Some(why) = code.and_then(|e| ctx.hub.may_send(&ctx.id, e, &ctx.info.model_ref).err()) {
            return Err(Failure::Refused(why));
        }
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
        if let Some(why) = code.and_then(|e| ctx.hub.may_send(&ctx.id, e, &ctx.info.model_ref).err()) {
            ctx.gate.release(ticket);
            return Err(Failure::Refused(why));
        }
        let req = ModelRequest {
            model_ref: ctx.info.model_ref.clone(),
            system: prompts::SYSTEM.to_string(),
            messages: messages.to_vec(),
            tools: if with_tools { vec![prompts::tool_spec()] } else { Vec::new() },
            options: ModelOptions { max_output_tokens: Some(OUTPUT_CAP), keep_alive: Some("30s".into()), ..Default::default() },
            layout: Default::default(),
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let project = code.map(|e| e.folder.clone());
        match CALL_PROJECT.scope(project, ctx.hub.client.complete(req, tx, ctx.live.kill.child_token())).await {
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
                if kagent_core::model::is_rule_refusal(&last) {
                    return Err(Failure::Refused(last));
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

/// A sample whose fields hold no secret (training.md section 18.3: every answer, of every source).
fn kept(d: prompts::Draft, code: bool) -> Result_ {
    if [&d.instruction, &d.solution, &d.explanation, &d.tests].iter().any(|f| kagent_core::secrets::find_secret(f).is_some()) {
        return Result_::Dropped("secret".into());
    }
    Result_::Kept(d, code)
}

/// A cell whose excerpt may not be sent: dropped, and the log names only the excerpt's relative path.
fn refused(ctx: &Ctx, cell: &Cell, code: Option<&Excerpt>, why: &str) -> Result_ {
    let path = code.map(|e| kagent_core::secrets::scrub(&e.path)).unwrap_or_default();
    ctx.hub.store.log(&ctx.id, &format!("cell {}: an excerpt of {path} was not sent: {}", cell.index, kagent_core::secrets::scrub(why)));
    Result_::Dropped("code-refused".into())
}

async fn one(ctx: Arc<Ctx>, cell: Cell) -> Result_ {
    let with_tools = ctx.info.tools;
    let code = super::cells::excerpt_for(&cell, ctx.code_share, &ctx.excerpts).cloned();
    // A fence of this request's own: the excerpt cannot know its marker, and one that holds the fence's words in any variant is refused.
    let marker = prompts::fence_marker();
    if let Some(why) = code.as_ref().and_then(|e| prompts::fence_refusal(&e.path, &e.text, &marker)) {
        return refused(&ctx, &cell, code.as_ref(), why);
    }
    let shown = code.as_ref().map(|e| (e.path.as_str(), e.text.as_str(), marker.as_str()));
    let first = Message::user(prompts::user_prompt(&cell, &ctx.tax, cell.index, with_tools, shown));
    let resp = match request(&ctx, std::slice::from_ref(&first), with_tools, code.as_ref()).await {
        Ok(r) => r,
        Err(Failure::Stopped) => return Result_::Stopped,
        Err(Failure::Refused(why)) => return refused(&ctx, &cell, code.as_ref(), &why),
        Err(Failure::Failed(m)) => {
            // A provider may echo part of the request in its error: scrubbed and cut short.
            let m: String = kagent_core::secrets::scrub(&m).chars().take(200).collect();
            ctx.hub.store.log(&ctx.id, &format!("cell {}: {m}", cell.index));
            return Result_::Dropped("error".into());
        }
    };
    let problem = match prompts::read_answer(&resp.text, &resp.tool_calls) {
        Ok(d) => return kept(d, code.is_some()),
        Err(Drop::Refused) => return Result_::Dropped("refused".into()),
        Err(d) => d,
    };
    // One repair pass: the model sees its own answer and what was wrong with it.
    let shown = resp.tool_calls.first().map(|c| c.input.to_string()).unwrap_or_else(|| resp.text.clone());
    let again = [first, Message::assistant(shown.clone(), Vec::new()), Message::user(prompts::repair_prompt(&shown, &problem.problem()))];
    match request(&ctx, &again, false, code.as_ref()).await {
        Ok(r) => match prompts::read_answer(&r.text, &r.tool_calls) {
            Ok(d) => kept(d, code.is_some()),
            Err(d) => Result_::Dropped(d.reason().into()),
        },
        Err(Failure::Stopped) => Result_::Stopped,
        Err(Failure::Refused(why)) => refused(&ctx, &cell, code.as_ref(), &why),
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
    // The datasets' rows first (training.md section 18.4); they do not count toward the teacher's target.
    super::dataset_import::import(hub, id, &config, &samples, &mut seen);
    let mut kept = samples.iter().filter(|s| !s.source.starts_with("dataset:")).count() as u32;
    let excerpts: Vec<Excerpt> = if config.code.is_empty() { Vec::new() } else { hub.store.read_lines(id, "code.jsonl") };
    let ctx = Arc::new(Ctx { id: id.to_string(), hub: hub.clone(), live: live.clone(), gate, info, tax, excerpts, code_share: config.code_share });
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
        let mut with_code = false;
        let outcome = match result {
            Result_::Stopped => continue,
            Result_::Dropped(reason) => reason,
            Result_::Kept(d, code) => {
                let hash = instruction_hash(&d.instruction);
                if seen.insert(hash.clone()) {
                    with_code = code;
                    let source = if code { "code" } else { "" }.to_string();
                    let sample = Sample { id: format!("s{:05}", cell.index), cell: cell.clone(), instruction: d.instruction, solution: d.solution, explanation: d.explanation, tests: d.tests, hash, source };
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
                s.counts.from_code += u32::from(with_code);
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
