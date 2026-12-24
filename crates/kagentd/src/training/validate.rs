//! The validation stage (training.md section 6): every sample gets one verdict from the sandboxed checker; then the two files that the
//! trainer and the evaluation read are made: `train.jsonl` (accepted, train concepts) and `heldout.jsonl` (accepted, held-out concepts, with tests).

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use serde_json::json;
use tokio::task::JoinSet;

use super::dataset_import::SourcesFile;
use super::datasets::in_hub_item;
use super::driver::StageEnd;
use super::rust_check::Env;
use super::store::Store;
use super::types::{Counts, Outcome, Pause, Sample, Verdict};
use super::{Live, Training};

/// How many samples are checked at once (each has its own target folder).
pub const SLOTS: usize = 2;

impl Training {
    /// The validator as the settings and the machine say now: the probe (cached for a minute), the toolchain and the limits.
    pub(crate) async fn validator_env(&self) -> Arc<Env> {
        if let Some(env) = self.validator.lock().unwrap().clone() {
            return env;
        }
        let cfg = self.settings.read().unwrap().training_config();
        let probe = self.probes.get().await;
        let home = std::env::var("HOME").ok();
        let toolchain = super::rust_check::discover(&cfg.cargo, home.as_deref());
        Arc::new(Env { probe, toolchain, require_clippy: cfg.require_clippy, compile: std::time::Duration::from_secs(cfg.compile_sec.into()), test: std::time::Duration::from_secs(cfg.test_sec.into()), memory_mb: cfg.memory_mb, tasks_max: cfg.tasks_max, root: self.store.root.clone() })
    }
}

/// The counts a list of verdicts comes to (the verdicts are the truth: a resumed stage starts from them).
pub fn tally(verdicts: &[Verdict]) -> (u32, u32, u32, BTreeMap<String, u32>) {
    let (mut a, mut r, mut s) = (0, 0, 0);
    let mut reasons: BTreeMap<String, u32> = BTreeMap::new();
    for v in verdicts {
        match v.outcome {
            Outcome::Accepted => a += 1,
            Outcome::Rejected => {
                r += 1;
                *reasons.entry(v.reason.clone()).or_default() += 1;
            }
            Outcome::Skipped => {
                s += 1;
                *reasons.entry(format!("skipped: {}", v.reason)).or_default() += 1;
            }
        }
    }
    (a, r, s, reasons)
}

fn apply(counts: &mut Counts, verdicts: &[Verdict]) {
    let (a, r, s, reasons) = tally(verdicts);
    (counts.accepted, counts.rejected, counts.skipped, counts.rejections) = (a, r, s, reasons);
}

/// Whether the run's samples hold Hub data (datasets.md section 8): a dataset of the run that is Hub data in the registry, in the run's own
/// record (`sources.json`), or by its place (inside a Hub item's folder).
pub(crate) fn holds_hub_data(hub: &Training, id: &str) -> bool {
    let Some(config) = hub.store.config(id) else { return false };
    if config.datasets.is_empty() {
        return false;
    }
    let recorded = std::fs::read_to_string(hub.store.file(id, "sources.json")).ok().and_then(|t| serde_json::from_str::<SourcesFile>(&t).ok()).map(|f| f.datasets).unwrap_or_default();
    let registry = hub.datasets_list();
    config.datasets.iter().any(|rd| {
        registry.iter().any(|d| d.id == rd.id && d.is_hub_data()) || recorded.iter().any(|r| r.id == rd.id && (r.hub || in_hub_item(std::path::Path::new(&r.path))))
    })
}

pub(super) async fn run(hub: &Arc<Training>, live: &Arc<Live>, id: &str) -> StageEnd {
    let env = hub.validator_env().await;
    if let Some((kind, why)) = env.unavailable() {
        return StageEnd::Pause(Pause::new(kind, why));
    }
    // Rows of a Hub dataset are compiled and run only in the strict sandbox (bwrap): asked before any sample runs.
    if holds_hub_data(hub, id) {
        if let Err(why) = super::sandbox::strict(&env.probe) {
            return StageEnd::Pause(Pause::new("sandbox", why));
        }
    }
    let samples: Vec<Sample> = hub.store.read_lines(id, "samples.jsonl");
    let mut verdicts: Vec<Verdict> = hub.store.read_lines(id, "verdicts.jsonl");
    let done: HashSet<String> = verdicts.iter().map(|v| v.id.clone()).collect();
    let mut pending = samples.iter().filter(|s| !done.contains(&s.id)).cloned().collect::<Vec<_>>().into_iter();
    let mut free: Vec<usize> = (0..SLOTS).collect();
    let mut set: JoinSet<(usize, Verdict)> = JoinSet::new();
    hub.update(id, |s| apply(&mut s.counts, &verdicts));
    loop {
        while !live.halt.is_cancelled() && !free.is_empty() {
            let Some(sample) = pending.next() else { break };
            let slot = free.pop().unwrap_or(0);
            let env = env.clone();
            set.spawn(async move {
                let (outcome, reason) = env.check(slot, &sample.solution, &sample.tests).await;
                (slot, Verdict { id: sample.id, outcome, reason })
            });
        }
        if set.is_empty() {
            break;
        }
        let joined = tokio::select! {
            r = set.join_next() => r,
            _ = live.kill.cancelled() => { set.abort_all(); None }
        };
        match joined {
            Some(Ok((slot, verdict))) => {
                free.push(slot);
                let _ = hub.store.append(id, "verdicts.jsonl", &verdict);
                verdicts.push(verdict);
                hub.update(id, |s| apply(&mut s.counts, &verdicts));
            }
            Some(Err(_)) => {}
            None if live.kill.is_cancelled() => break,
            None => {}
        }
    }
    if live.halt.is_cancelled() {
        return StageEnd::Halt;
    }
    match build_sets(&hub.store, id, &samples, &verdicts) {
        Ok((train, held)) => {
            hub.update(id, |s| {
                s.counts.train_accepted = train;
                s.counts.heldout_accepted = held;
            });
            StageEnd::Done
        }
        Err(e) => StageEnd::Fail(format!("the training files could not be written: {e}")),
    }
}

/// `train.jsonl` and `heldout.jsonl` from the accepted samples; the numbers of lines.
pub fn build_sets(store: &Store, id: &str, samples: &[Sample], verdicts: &[Verdict]) -> std::io::Result<(u32, u32)> {
    let accepted: HashSet<&str> = verdicts.iter().filter(|v| v.outcome == Outcome::Accepted).map(|v| v.id.as_str()).collect();
    let (mut train, mut held) = (Vec::new(), Vec::new());
    for s in samples.iter().filter(|s| accepted.contains(s.id.as_str())) {
        if s.cell.heldout {
            if !s.tests.trim().is_empty() {
                held.push(json!({"id": s.id, "hash": s.hash, "concept": s.cell.concept, "instruction": s.instruction, "solution": s.solution, "tests": s.tests}));
            }
        } else {
            train.push(json!({"id": s.id, "hash": s.hash, "concept": s.cell.concept, "messages": [{"role": "user", "content": s.instruction}, {"role": "assistant", "content": answer_text(s)}]}));
        }
    }
    store.rewrite(id, "train.jsonl", &train)?;
    store.rewrite(id, "heldout.jsonl", &held)?;
    Ok((train.len() as u32, held.len() as u32))
}

/// What the student learns to say: the code, its tests, then why.
fn answer_text(s: &Sample) -> String {
    let mut t = format!("```rust\n{}\n```\n", s.solution.trim());
    if !s.tests.trim().is_empty() {
        t.push_str(&format!("\nTests:\n\n```rust\n{}\n```\n", s.tests.trim()));
    }
    t.push_str(&format!("\n{}", s.explanation.trim()));
    t
}
