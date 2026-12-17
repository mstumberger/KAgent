//! The worker of a run: the stages in order, and what ends each one (training.md section 3).

use std::sync::atomic::Ordering;
use std::sync::Arc;

use super::types::{Pause, RunState, Stage};
use super::{Live, Training};

/// How a stage ended.
pub(crate) enum StageEnd {
    /// The stage is complete: the next one runs.
    Done,
    /// The worker was halted (a pause or a cancel): `Live` says which.
    Halt,
    /// The stage cannot go on for a reason of its own (a cap, no environment); `automatic` ones wait and go on.
    Pause(Pause),
    Fail(String),
}

pub(crate) async fn drive(hub: Arc<Training>, live: Arc<Live>, id: String) {
    let Some(mut stage) = hub.state(&id).and_then(|s| s.stage).or(Some(Stage::Generating)) else { return };
    loop {
        hub.update(&id, |s| {
            s.state = stage.state();
            s.stage = Some(stage);
            s.pause = None;
        });
        let end = if live.halt.is_cancelled() { StageEnd::Halt } else { run_stage(&hub, &live, &id, stage).await };
        match end {
            #[cfg(test)]
            StageEnd::Done if *hub.stop_after.lock().unwrap() == Some(stage) => {
                set_paused(&hub, &id, stage.next().unwrap_or(stage), Pause::new("owner", "the test stops here"));
                return;
            }
            StageEnd::Done => match stage.next() {
                Some(next) => stage = next,
                None => {
                    hub.update(&id, |s| {
                        s.state = RunState::Done;
                        s.stage = None;
                    });
                    let offered = hub.state(&id).and_then(|s| s.model).filter(|m| m.offered);
                    let label = hub.store.config(&id).map(|c| c.name).unwrap_or_default();
                    match offered {
                        Some(_) => hub.notify(&id, "info", format!("The model {label} beats its base: it can be used for a job (Settings, Training)")),
                        None => hub.notify(&id, "info", format!("The training run {label} is done; the model was not offered (see the numbers on the Training page)")),
                    }
                    return;
                }
            },
            StageEnd::Halt => {
                halted(&hub, &live, &id, stage);
                return;
            }
            StageEnd::Pause(p) if p.is_automatic() => {
                // The night starts or the card is free: it goes on by itself (the owner chose that at Start).
                set_paused(&hub, &id, stage, p);
                if !wait_open(&hub, &live, &id, stage).await {
                    halted(&hub, &live, &id, stage);
                    return;
                }
            }
            StageEnd::Pause(p) => {
                set_paused(&hub, &id, stage, p);
                return;
            }
            StageEnd::Fail(message) => {
                hub.store.log(&id, &format!("failed: {message}"));
                hub.update(&id, |s| {
                    s.state = RunState::Failed;
                    s.stage = Some(stage);
                    s.error = Some(message.clone());
                });
                hub.notify(&id, "error", format!("The training run {id} failed: {message}"));
                return;
            }
        }
    }
}

fn halted(hub: &Training, live: &Live, id: &str, stage: Stage) {
    if live.cancelled.load(Ordering::SeqCst) {
        hub.update(id, |s| {
            s.state = RunState::Cancelled;
            s.pause = None;
        });
    } else {
        let why = live.why.lock().unwrap().clone().unwrap_or_else(|| Pause::new("owner", "paused"));
        set_paused(hub, id, stage, why);
    }
}

/// Wait while the gate of `stage` is closed; false when the run was halted meanwhile.
async fn wait_open(hub: &Arc<Training>, live: &Arc<Live>, id: &str, stage: Stage) -> bool {
    loop {
        tokio::select! {
            _ = tokio::time::sleep(hub.timing.poll) => {}
            _ = live.halt.cancelled() => return false,
        }
        let closed = match (hub.store.config(id), stage) {
            (Some(config), s) if super::trainer::uses_card(s) => match super::students::find(&config.student) {
                Some(student) => hub.gate(&config, &student, false).await,
                None => None,
            },
            _ => None,
        };
        match closed {
            None => return true,
            Some(p) => {
                hub.update(id, |s| s.pause = Some(p));
            }
        }
    }
}

fn set_paused(hub: &Training, id: &str, stage: Stage, pause: Pause) {
    hub.store.log(id, &format!("paused ({}): {}", pause.kind, pause.message));
    hub.update(id, |s| {
        s.state = RunState::Paused;
        s.stage = Some(stage);
        s.pause = Some(pause);
    });
}

async fn run_stage(hub: &Arc<Training>, live: &Arc<Live>, id: &str, stage: Stage) -> StageEnd {
    match stage {
        Stage::Generating => match plan(hub, id) {
            Ok(()) => super::generate::run(hub, live, id).await,
            Err(e) => StageEnd::Fail(e),
        },
        Stage::Validating => super::validate::run(hub, live, id).await,
        Stage::Training => super::trainer::run(hub, live, id).await,
        Stage::Evaluating => super::eval::run(hub, live, id).await,
    }
}

/// `plan.json`: the cells of the run, drawn once from the seed (a resumed run reads the same file).
fn plan(hub: &Training, id: &str) -> Result<(), String> {
    if hub.store.file(id, "plan.json").is_file() {
        return Ok(());
    }
    let config = hub.store.config(id).ok_or("the run has no config")?;
    let taxonomy = super::taxonomy::shipped(&config.language).ok_or("no taxonomy")?;
    let cells = taxonomy.sample(config.budget.samples, config.seed);
    super::store::write_atomic(&hub.store.file(id, "plan.json"), &serde_json::to_string(&cells).unwrap_or_default()).map_err(|e| e.to_string())
}
