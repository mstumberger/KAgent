//! The training stage with a fake trainer (training.md sections 9 and 10): a script that writes checkpoints and a loss curve on a schedule, a fake
//! "model loaded" signal and a fake clock. No real training was run.

use std::time::Duration;

use chrono::TimeZone;

use super::tests::{rig, Rig};
use super::types::tests::test_config;
use super::types::{Pause, RunState, Stage, When};
use super::*;

/// Eight steps, a checkpoint every two, `step_ms` apart; honours `--resume` and the pause file (exits 75 right after a checkpoint).
const FAKE: &str = r#"
import json, os, sys, time
args = sys.argv[1:]
cfg = json.load(open(args[args.index("--config") + 1]))
start = 0
if "--resume" in args:
    start = int(open(os.path.join(args[args.index("--resume") + 1], "step.txt")).read())
total = int(os.environ.get("FAKE_TOTAL", "0") or 0) or 16
open(os.path.join(os.path.dirname(args[args.index("--config") + 1]), "trainer.pid"), "w").write(str(os.getpid()))
print(json.dumps({"event": "start", "total": total}), flush=True)
for step in range(start + 1, total + 1):
    time.sleep(0.08)
    print(json.dumps({"event": "loss", "step": step, "loss": 3.0 / step}), flush=True)
    if step % 2 == 0:
        path = os.path.join(cfg["checkpoints"], "checkpoint-%d" % step)
        os.makedirs(path, exist_ok=True)
        open(os.path.join(path, "step.txt"), "w").write(str(step))
        print(json.dumps({"event": "checkpoint", "step": step, "path": path}), flush=True)
        if os.path.exists(cfg["pauseFile"]) and step < total:
            sys.exit(75)
os.makedirs(os.path.join(cfg["out"], "adapter"), exist_ok=True)
open(os.path.join(cfg["out"], "adapter", "adapter_config.json"), "w").write("{}")
open(os.path.join(cfg["out"], "fake.gguf"), "wb").write(b"GGUF")
print(json.dumps({"event": "done", "gguf": os.path.join(cfg["out"], "fake.gguf"), "adapter": os.path.join(cfg["out"], "adapter")}), flush=True)
"#;

fn fake_trainer(r: &Rig) {
    let path = r.dir.path().join("fake_trainer.py");
    std::fs::write(&path, FAKE).unwrap();
    *r.t.trainer.lock().unwrap() = Some(vec!["python3".into(), path.display().to_string()]);
}

/// A run that is validated: `n` accepted train samples, paused at the training stage.
fn validated_run(r: &Rig, n: u32, when: When) -> String {
    let mut c = test_config();
    c.when = when;
    let s = r.t.store.create(&c).unwrap();
    r.t.update(&s.id, |st| {
        st.state = RunState::Paused;
        st.stage = Some(Stage::Training);
        st.pause = Some(Pause::new("owner", "test"));
        st.counts.train_accepted = n;
        st.counts.accepted = n;
    });
    s.id
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..600 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("never happened: {what}");
}

fn lines(r: &Rig, id: &str) -> Vec<u64> {
    r.t.store.read_lines::<serde_json::Value>(id, "loss.jsonl").iter().map(|v| v["step"].as_u64().unwrap()).collect()
}

#[tokio::test]
async fn the_run_trains_to_the_end_and_the_model_is_kept_with_its_provenance() {
    let r = rig();
    fake_trainer(&r);
    *r.t.stop_after.lock().unwrap() = Some(Stage::Training);
    let id = validated_run(&r, 25, When::Now);
    r.t.resume(&id, None).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&id).unwrap();
    assert_eq!(st.pause.as_ref().map(|p| p.message.as_str()), Some("the test stops here"), "{:?} {:?}", st.pause, st.error);
    assert_eq!((st.train.step, st.train.total), (16, 16));
    assert!(st.train.checkpoint.as_deref().unwrap().ends_with("checkpoint-16"));
    assert_eq!(lines(&r, &id), (1..=16).collect::<Vec<u64>>());
    let gguf = r.host.models.join("kagent/trained/rust-coder-9b-v1/rust-coder-9b-v1.gguf");
    assert!(gguf.is_file() && gguf.parent().unwrap().join("adapter/adapter_config.json").is_file());
    assert_eq!(st.model.unwrap().gguf, gguf.display().to_string());
    assert_eq!(register::provenance_of(&gguf).unwrap()["student"], "qwen2.5-coder-7b");
    let cfg: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(r.t.store.file(&id, "train_config.json")).unwrap()).unwrap();
    assert_eq!((cfg["base"].as_str(), cfg["instructionPart"].as_str()), (Some("unsloth/Qwen2.5-Coder-7B-Instruct-bnb-4bit"), Some("<|im_start|>user\n")));
    assert!(cfg["dataset"].as_str().unwrap().ends_with("train.jsonl") && cfg.get("maxSteps").is_none());
}

#[tokio::test]
async fn too_few_samples_to_train_on_fail_the_run_and_say_how_many() {
    let r = rig();
    fake_trainer(&r);
    let id = validated_run(&r, 7, When::Now);
    r.t.resume(&id, None).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&id).unwrap();
    assert_eq!(st.state, RunState::Failed);
    assert!(st.error.unwrap().contains("only 7 samples"));
}

#[tokio::test]
async fn without_the_environment_the_run_pauses_and_says_so() {
    let r = rig();
    let id = validated_run(&r, 25, When::Now);
    r.t.resume(&id, None).unwrap();
    r.t.wait_idle().await;
    let p = r.t.state(&id).unwrap().pause.unwrap();
    assert_eq!(p.kind, "environment");
    assert!(p.message.contains("Set up the training environment"));
}

#[tokio::test]
async fn training_waits_for_the_night_window_and_starts_by_itself_when_it_comes() {
    let r = rig();
    fake_trainer(&r);
    *r.t.stop_after.lock().unwrap() = Some(Stage::Training);
    *r.host.now.lock().unwrap() = chrono::Local.with_ymd_and_hms(2026, 11, 29, 14, 0, 0).unwrap();
    let id = validated_run(&r, 25, When::Window);
    r.t.resume(&id, None).unwrap();
    until("waiting for the window", || r.t.state(&id).unwrap().pause.is_some_and(|p| p.kind == "window")).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(lines(&r, &id).is_empty(), "nothing trained in daylight");
    assert!(r.t.resume(&id, None).is_err(), "it continues by itself: a click is not needed");
    *r.host.now.lock().unwrap() = chrono::Local.with_ymd_and_hms(2026, 11, 29, 23, 5, 0).unwrap();
    r.t.wait_idle().await;
    assert_eq!(lines(&r, &id).len(), 16);
    // "now" overrides the window.
    let id2 = validated_run(&r, 25, When::Now);
    *r.host.now.lock().unwrap() = chrono::Local.with_ymd_and_hms(2026, 11, 30, 14, 0, 0).unwrap();
    r.t.resume(&id2, None).unwrap();
    r.t.wait_idle().await;
    assert_eq!(lines(&r, &id2).len(), 16);
}

#[tokio::test]
async fn a_model_loaded_before_the_start_holds_it_back_and_one_loaded_during_it_pauses_at_the_next_checkpoint() {
    let r = rig();
    fake_trainer(&r);
    *r.t.stop_after.lock().unwrap() = Some(Stage::Training);
    *r.host.loaded.lock().unwrap() = vec!["qwen3:8b".into()];
    let id = validated_run(&r, 25, When::Now);
    r.t.resume(&id, None).unwrap();
    until("card busy", || r.t.state(&id).unwrap().pause.is_some_and(|p| p.kind == "card")).await;
    assert!(lines(&r, &id).is_empty(), "the card is in use: no training");
    r.host.loaded.lock().unwrap().clear();
    until("training began", || !lines(&r, &id).is_empty()).await;
    // The owner starts a chat model: the trainer stops after its next checkpoint, the run is paused for the card.
    *r.host.loaded.lock().unwrap() = vec!["gemma3:12b".into()];
    until("paused for the card", || r.t.state(&id).unwrap().state == RunState::Paused && r.t.state(&id).unwrap().pause.is_some_and(|p| p.kind == "card" && p.message.contains("gemma3:12b"))).await;
    until("the trainer was stopped", || r.t.store.file(&id, "checkpoints").read_dir().map(|d| d.count() > 0).unwrap_or(false)).await;
    let stopped_at = *lines(&r, &id).last().unwrap();
    assert!(stopped_at.is_multiple_of(2) && stopped_at < 16, "it stopped at a checkpoint, before the end: {stopped_at}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(*lines(&r, &id).last().unwrap(), stopped_at, "the trainer does not go on while the card is in use");
    assert!(!r.t.store.file(&id, "pause").exists(), "the flag is taken away again");
    // The card is free again: it continues from the checkpoint, by itself, to the end.
    r.host.loaded.lock().unwrap().clear();
    r.t.wait_idle().await;
    assert_eq!(lines(&r, &id), (1..=16).collect::<Vec<u64>>(), "no step twice, none lost");
    assert!(r.t.store.log_tail(&id, 50).iter().any(|l| l.contains("resuming from") && l.contains(&format!("checkpoint-{stopped_at}"))));
}

#[tokio::test]
async fn the_owners_pause_stops_at_a_checkpoint_and_a_click_resumes_it() {
    let r = rig();
    fake_trainer(&r);
    *r.t.stop_after.lock().unwrap() = Some(Stage::Training);
    let id = validated_run(&r, 25, When::Now);
    r.t.resume(&id, None).unwrap();
    until("training began", || !lines(&r, &id).is_empty()).await;
    r.t.pause(&id).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&id).unwrap();
    assert_eq!((st.state, st.pause.unwrap().kind), (RunState::Paused, "owner".into()));
    let at = *lines(&r, &id).last().unwrap();
    assert!(at.is_multiple_of(2) && at < 16, "{at}");
    r.t.resume(&id, None).unwrap();
    r.t.wait_idle().await;
    assert_eq!(lines(&r, &id), (1..=16).collect::<Vec<u64>>());
}

#[tokio::test]
async fn cancel_ends_the_trainers_process_group() {
    let r = rig();
    fake_trainer(&r);
    let id = validated_run(&r, 25, When::Now);
    r.t.resume(&id, None).unwrap();
    until("training began", || r.t.store.file(&id, "trainer.pid").is_file() && !lines(&r, &id).is_empty()).await;
    let pid: u32 = std::fs::read_to_string(r.t.store.file(&id, "trainer.pid")).unwrap().trim().parse().unwrap();
    r.t.cancel(&id).unwrap();
    r.t.wait_idle().await;
    assert_eq!(r.t.state(&id).unwrap().state, RunState::Cancelled);
    until("the process is gone", || !kagent_core::tools::exec::group_alive(pid)).await;
}

#[test]
fn the_trainers_config_and_the_newest_checkpoint() {
    let d = tempfile::tempdir().unwrap();
    for n in [50, 100, 20] {
        std::fs::create_dir_all(d.path().join(format!("checkpoint-{n}"))).unwrap();
    }
    std::fs::write(d.path().join("checkpoint-999"), "a file, not a checkpoint").unwrap();
    std::fs::create_dir_all(d.path().join("other")).unwrap();
    assert!(trainer::newest_checkpoint(d.path()).unwrap().ends_with("checkpoint-100"));
    assert!(trainer::newest_checkpoint(&d.path().join("none")).is_none());
    let llama = students::find("llama-3.1-8b").unwrap();
    let mut c = test_config();
    c.try_pipeline = true;
    let cfg = trainer_config(&c, &llama, d.path());
    assert_eq!((cfg["maxSteps"].as_u64(), cfg["checkpointEvery"].as_u64(), cfg["epochs"].as_f64()), (Some(30), Some(10), Some(1.0)));
    assert!(cfg["responsePart"].as_str().unwrap().contains("assistant<|end_header_id|>"));
}

fn trainer_config(c: &types::RunConfig, s: &students::Student, d: &std::path::Path) -> serde_json::Value {
    trainer::train_config_for_tests(c, s, d)
}
