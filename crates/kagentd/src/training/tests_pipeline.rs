//! A whole run with fakes: the scripted teacher and model, the real sandboxed validator, the fake trainer. This is "Try the pipeline" under test:
//! every step runs, and the result is never offered. Real training was never run.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::model::ModelResponse;
use kagent_core::protocol::ToolCall;
use serde_json::json;

use super::rust_check::Env;
use super::tests_validate::real_toolchain;
use super::tests::{rig_with, Scripted};
use super::tests_sandbox::probe_or_skip;
use super::types::tests::test_config;
use super::types::RunState;
use super::*;

fn number_after(text: &str, marker: &str) -> Option<u32> {
    let at = text.find(marker)? + marker.len();
    text[at..].chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
}

#[tokio::test]
async fn the_try_of_the_pipeline_runs_every_step_and_is_never_offered() {
    let Some(probe) = probe_or_skip().await else { return };
    let Some(toolchain) = real_toolchain(false) else { return };
    let toolchain = Ok(toolchain);
    let general = eval::general();
    let teacher = Scripted::new(move |_, req| {
        let prompt = req.messages.last().map(|m| m.content.clone()).unwrap_or_default();
        if req.system.contains("training data") {
            // The teacher: sample n is a function that adds n, with a test.
            let n = number_after(&prompt, "Variation: ").unwrap_or(0);
            let input = json!({
                "instruction": format!("Task number {n}: write pub fn add_{n}(x: i32) -> i32 that adds {n} to its argument."),
                "solution": format!("pub fn add_{n}(x: i32) -> i32 {{ x + {n} }}"),
                "explanation": "A plain addition; the trap would be overflow, which is out of scope for this exercise.",
                "tests": format!("#[cfg(test)]\nmod tests {{\n    use super::*;\n    #[test]\n    fn adds() {{\n        assert_eq!(add_{n}(1), {});\n    }}\n}}", 1 + n),
            });
            return Ok(ModelResponse { tool_calls: vec![ToolCall { id: "c".into(), name: prompts::TOOL_NAME.into(), input }], ..Default::default() });
        }
        // The local models of the evaluation: the base answers wrongly, the trained one rightly.
        if req.model_ref.contains("base") {
            return Ok(ModelResponse { text: "```rust\npub fn nothing() -> i32 { undefined_name }\n```".into(), ..Default::default() });
        }
        let code = match number_after(&prompt, "Task number ") {
            Some(n) => format!("pub fn add_{n}(x: i32) -> i32 {{ x + {n} }}"),
            None => general.iter().find(|g| prompt.starts_with(&g.instruction)).map(|g| g.solution.clone()).unwrap_or_default(),
        };
        Ok(ModelResponse { text: format!("```rust\n{code}\n```"), ..Default::default() })
    });
    let r = rig_with(teacher, super::tests::local_teacher());
    r.host.refs.lock().unwrap().push(("qwen2.5-coder:1.5b".into(), "ollama::base".into()));
    let path = r.dir.path().join("fake_trainer.py");
    std::fs::write(&path, "import json, os, sys\nargs = sys.argv[1:]\ncfg = json.load(open(args[args.index('--config') + 1]))\nfor s in range(1, 5):\n    print(json.dumps({'event': 'loss', 'step': s, 'loss': 1.0 / s}), flush=True)\nos.makedirs(cfg['out'], exist_ok=True)\nopen(os.path.join(cfg['out'], 'f.gguf'), 'wb').write(b'GGUF')\nprint(json.dumps({'event': 'done', 'gguf': os.path.join(cfg['out'], 'f.gguf')}), flush=True)\n").unwrap();
    *r.t.trainer.lock().unwrap() = Some(vec!["python3".into(), path.display().to_string()]);
    *r.t.validator.lock().unwrap() = Some(Arc::new(Env { probe, toolchain, require_clippy: false, compile: Duration::from_secs(120), test: Duration::from_secs(10), memory_mb: 4096, tasks_max: 256, root: r.t.store.root.clone() }));
    let mut c = test_config();
    c.name = "pipeline-test".into();
    c.student = "qwen2.5-coder-1.5b".into();
    c.try_pipeline = true;
    c.budget.samples = 20;
    c.budget.max_usd = None;
    c.budget.concurrency = 2;
    c.when = types::When::Now;
    let s = r.t.start(c).unwrap();
    r.t.wait_idle().await;
    let st = r.t.state(&s.id).unwrap();
    assert_eq!(st.state, RunState::Done, "{:?} {:?} {:?}", st.error, st.pause, r.t.store.log_tail(&s.id, 10));
    assert_eq!(st.stage, None);
    assert_eq!((st.counts.generated, st.counts.accepted, st.counts.rejected), (20, 20, 0));
    assert!(st.counts.train_accepted >= 15 && st.counts.heldout_accepted >= 2, "{:?}", st.counts);
    for file in ["plan.json", "samples.jsonl", "verdicts.jsonl", "train.jsonl", "heldout.jsonl", "loss.jsonl", "train_config.json", "eval_rows.jsonl", "eval.json", "log.txt"] {
        assert!(r.t.store.file(&s.id, file).is_file(), "{file}");
    }
    let m = st.model.unwrap();
    assert!(std::path::Path::new(&m.gguf).is_file() && m.gguf.contains("trained/pipeline-test-v1"));
    assert!(!m.offered && m.reasons[0].contains("try of the pipeline"), "{m:?}");
    assert!(r.host.registered.lock().unwrap().is_empty(), "not offered, so not left in the runtime");
    let v = r.t.run_view(&s.id).unwrap();
    assert_eq!(v["eval"]["general"]["trained"], 12, "the trained model's answers were checked by the same validator");
    assert_eq!(v["eval"]["general"]["base"], 0);
    assert_eq!(v["loss"].as_array().unwrap().len(), 4);
}
