//! The training stage (training.md sections 9 and 10): the trainer is a child process in its own scope. It starts when the card is free, it
//! writes checkpoints, and it stops at the next one when the owner needs the card (or presses Pause); then it is started again from there.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, BufReader};

use super::card::{self, Look};
use super::driver::StageEnd;
use super::students::{self, Student};
use super::types::{Pause, RunConfig, Stage};
use super::{Live, Training};

/// At least this many accepted samples of the train concepts: fewer teach nothing (a try of the pipeline needs five).
pub const MIN_TRAIN: u32 = 20;
pub const MIN_TRAIN_TRY: u32 = 5;
const SCRIPT: &str = include_str!("data/train_qlora.py");
/// The exit code of the trainer when it stopped at a checkpoint because it was asked to.
pub const EXIT_PAUSED: i32 = 75;

#[derive(Debug, Deserialize)]
struct Event {
    event: String,
    #[serde(default)]
    step: u64,
    #[serde(default)]
    total: u64,
    #[serde(default)]
    loss: Option<f64>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    gguf: Option<String>,
    #[serde(default)]
    adapter: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

impl Training {
    /// Whether the card may be used by this run now; `holding`: the run has it already (the memory is not asked).
    pub(crate) async fn gate(&self, config: &RunConfig, student: &Student, holding: bool) -> Option<Pause> {
        let cfg = self.settings.read().unwrap().training_config();
        let loaded = self.host.loaded().await;
        let vram = self.host.vram().await;
        card::closed(&Look { when: config.when, now: self.host.now(), window: (&cfg.window_from, &cfg.window_to), loaded: &loaded, vram, need_mb: if holding { 0 } else { student.need_mb } })
    }
}

/// The newest `checkpoint-<step>` folder of `dir`.
pub fn newest_checkpoint(dir: &Path) -> Option<PathBuf> {
    let mut found: Vec<(u64, PathBuf)> = std::fs::read_dir(dir).ok()?.flatten().filter_map(|e| Some((e.file_name().to_str()?.strip_prefix("checkpoint-")?.parse::<u64>().ok()?, e.path()))).filter(|(_, p)| p.is_dir()).collect();
    found.sort();
    found.pop().map(|(_, p)| p)
}

fn train_config(config: &RunConfig, student: &Student, run_dir: &Path) -> serde_json::Value {
    let (instruction_part, response_part) = match student.template.as_str() {
        "llama3" => ("<|start_header_id|>user<|end_header_id|>\n\n", "<|start_header_id|>assistant<|end_header_id|>\n\n"),
        _ => ("<|im_start|>user\n", "<|im_start|>assistant\n"),
    };
    let mut c = json!({
        "base": student.hf, "dataset": run_dir.join("train.jsonl"), "checkpoints": run_dir.join("checkpoints"), "out": run_dir.join("out"), "name": config.name,
        "epochs": if config.try_pipeline { 1.0 } else { 2.0 }, "lr": 2e-4, "seqlen": 2048, "bsz": 2, "ga": 4, "loraR": 16,
        "checkpointEvery": if config.try_pipeline { 10 } else { 50 }, "pauseFile": run_dir.join("pause"), "template": student.template,
        "instructionPart": instruction_part, "responsePart": response_part, "export": "q4_k_m",
    });
    if config.try_pipeline {
        c["maxSteps"] = json!(30);
    }
    c
}

#[cfg(test)]
pub(super) fn train_config_for_tests(config: &RunConfig, student: &Student, run_dir: &Path) -> serde_json::Value {
    train_config(config, student, run_dir)
}

pub(super) async fn run(hub: &Arc<Training>, live: &Arc<Live>, id: &str) -> StageEnd {
    let Some(config) = hub.store.config(id) else { return StageEnd::Fail("the run has no config".into()) };
    let Some(student) = students::find(&config.student) else { return StageEnd::Fail(format!("{} is not in the list of bases", config.student)) };
    let state = hub.state(id).unwrap_or_else(|| unreachable!("a run being driven has a state"));
    let need = if config.try_pipeline { MIN_TRAIN_TRY } else { MIN_TRAIN };
    if state.counts.train_accepted < need {
        return StageEnd::Fail(format!("only {} samples of the train concepts passed the checks: at least {need} are needed to train on", state.counts.train_accepted));
    }
    let run_dir = hub.store.run_dir(id);
    let fake = hub.trainer.lock().unwrap().clone();
    let (program, script_args): (String, Vec<String>) = match (&fake, hub.env_python()) {
        (Some(argv), _) => (argv[0].clone(), argv[1..].to_vec()),
        (None, Some(py)) => {
            let script = run_dir.join("train_qlora.py");
            if let Err(e) = std::fs::write(&script, SCRIPT) {
                return StageEnd::Fail(format!("the trainer's script could not be written: {e}"));
            }
            (py.display().to_string(), vec![script.display().to_string()])
        }
        (None, None) => return StageEnd::Pause(Pause::new("environment", "the training environment is not set up: press \"Set up the training environment\" on the Training page, then Resume")),
    };
    if let Some(p) = hub.gate(&config, &student, false).await {
        return StageEnd::Pause(p);
    }
    let _ = std::fs::remove_file(run_dir.join("pause"));
    let _ = std::fs::create_dir_all(run_dir.join("checkpoints"));
    let _ = std::fs::create_dir_all(run_dir.join("out"));
    let cfg_path = run_dir.join("train_config.json");
    if let Err(e) = super::store::write_atomic(&cfg_path, &serde_json::to_string_pretty(&train_config(&config, &student, &run_dir)).unwrap_or_default()) {
        return StageEnd::Fail(format!("the trainer's config could not be written: {e}"));
    }
    let mut args = script_args;
    args.extend(["--config".into(), cfg_path.display().to_string()]);
    if let Some(ckpt) = newest_checkpoint(&run_dir.join("checkpoints")) {
        hub.store.log(id, &format!("resuming from {}", ckpt.display()));
        args.extend(["--resume".into(), ckpt.display().to_string()]);
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
    let systemd_run = crate::appwin::scope::under_systemd().then(|| kagent_core::tools::xdg::which("systemd-run")).flatten();
    let argv = crate::coders::env::command(&program, &args, false, &shell, systemd_run.as_deref().map(|p| (p, "KAgent training")));
    hub.store.log(id, &format!("trainer: {}", argv.join(" ")));
    let env = match hub.child_env() {
        Ok(e) => e,
        Err(why) => return StageEnd::Fail(why),
    };
    let mut child = match crate::coders::runner::spawn(&argv, &env, &run_dir) {
        Ok(c) => c,
        Err(e) => return StageEnd::Fail(format!("the trainer could not be started: {e}")),
    };
    drop(child.stdin.take());
    let pid = child.id().unwrap_or(0);
    let stderr = crate::coders::runner::keep_stderr(&mut child);
    let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    let mut tick = tokio::time::interval(hub.timing.poll);
    let (mut asked, mut halted, mut why): (bool, bool, Option<Pause>) = (false, false, None);
    let (mut gguf, mut adapter, mut said): (Option<String>, Option<String>, Option<String>) = (None, None, None);
    loop {
        tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(l)) => match serde_json::from_str::<Event>(&l) {
                    Ok(e) => match e.event.as_str() {
                        "start" => { hub.update(id, |s| s.train.total = e.total); }
                        "loss" => {
                            let _ = hub.store.append(id, "loss.jsonl", &json!({"step": e.step, "loss": e.loss}));
                            hub.update(id, |s| { s.train.step = e.step; s.train.loss = e.loss; });
                        }
                        "checkpoint" => { hub.update(id, |s| s.train.checkpoint = e.path.clone()); }
                        "done" => { gguf = e.gguf; adapter = e.adapter; }
                        "error" => said = e.message,
                        _ => {}
                    },
                    Err(_) => hub.store.log(id, &format!("trainer: {}", l.chars().take(300).collect::<String>())),
                },
                _ => break,
            },
            _ = tick.tick(), if !asked => {
                if let Some(p) = hub.gate(&config, &student, true).await {
                    hub.store.log(id, &format!("asking the trainer to stop at the next checkpoint: {}", p.message));
                    let _ = std::fs::write(run_dir.join("pause"), "pause");
                    (asked, why) = (true, Some(p));
                }
            }
            _ = live.halt.cancelled(), if !halted => {
                halted = true;
                if !live.kill.is_cancelled() {
                    hub.store.log(id, "asking the trainer to stop at the next checkpoint: paused by you");
                    let _ = std::fs::write(run_dir.join("pause"), "pause");
                }
            }
            _ = live.kill.cancelled() => {
                crate::coders::runner::kill(pid).await;
                let _ = child.wait().await;
                return StageEnd::Halt;
            }
        }
    }
    let code = tokio::time::timeout(std::time::Duration::from_secs(30), child.wait()).await.ok().and_then(Result::ok).and_then(|s| s.code());
    if code.is_none() {
        crate::coders::runner::kill(pid).await;
    }
    let tail = tokio::time::timeout(std::time::Duration::from_secs(2), stderr).await.ok().and_then(Result::ok).unwrap_or_default();
    let _ = std::fs::remove_file(run_dir.join("pause"));
    match (code, gguf) {
        (Some(0), Some(g)) => finish(hub, id, &config, &g, adapter.as_deref()),
        (Some(EXIT_PAUSED), _) if halted => StageEnd::Halt,
        (Some(EXIT_PAUSED), _) if why.is_some() => StageEnd::Pause(why.unwrap_or_else(|| Pause::new("card", "the card is in use"))),
        (Some(EXIT_PAUSED), _) => StageEnd::Fail("the trainer stopped at a checkpoint without being asked".into()),
        (c, _) => {
            let tail: String = tail.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ");
            StageEnd::Fail(said.unwrap_or_else(|| format!("the trainer ended with {} and made no model{}", c.map_or("a signal".to_string(), |c| format!("code {c}")), if tail.is_empty() { String::new() } else { format!(": {tail}") })))
        }
    }
}

fn finish(hub: &Arc<Training>, id: &str, config: &RunConfig, gguf: &str, adapter: Option<&str>) -> StageEnd {
    let Some(state) = hub.state(id) else { return StageEnd::Fail("the run is gone".into()) };
    let run_dir = hub.store.run_dir(id);
    let placed = hub.host.models_root().and_then(|root| super::register::place(&root, config, &state, &run_dir, Path::new(gguf), adapter.map(Path::new)));
    match placed {
        Ok(path) => {
            hub.update(id, |s| {
                s.model = Some(super::types::ModelResult { dir: path.parent().map(|p| p.display().to_string()).unwrap_or_default(), gguf: path.display().to_string(), ..Default::default() });
            });
            hub.store.log(id, &format!("the model is kept at {}", path.display()));
            StageEnd::Done
        }
        Err(e) => StageEnd::Fail(e),
    }
}

/// The stage a wait belongs to: only training and evaluation use the card.
pub(super) fn uses_card(stage: Stage) -> bool {
    matches!(stage, Stage::Training | Stage::Evaluating)
}
