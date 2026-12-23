//! The evaluation with a scripted local model and the real validator (training.md section 12): the base and the trained model answer the same
//! tasks, the answers are checked in the sandbox, and the offer follows the rule. Also the shipped general tasks, and "use this model for".

use std::sync::Arc;
use std::time::Duration;

use kagent_core::model::{ModelRequest, ModelResponse};
use serde_json::json;

use super::eval::{extract_code, general};
use super::rust_check::Env;
use super::tests_validate::real_toolchain;
use super::tests::{rig_with, Rig, Scripted};
use super::tests_sandbox::probe_or_skip;
use super::types::tests::test_config;
use super::types::{ModelResult, Pause, RunState, Stage};
use super::*;

const BAD: &str = "```rust\npub fn nothing() -> i32 { undefined_name }\n```";

#[test]
fn the_code_of_an_answer_is_the_last_fenced_block_with_a_function() {
    assert_eq!(extract_code("Sure:\n```rust\npub fn a() {}\n```\nDone.").unwrap(), "pub fn a() {}");
    assert_eq!(extract_code("```\nstruct S;\n```").unwrap(), "struct S;");
    assert_eq!(extract_code("```text\nnot code\n```\n```rust\nfn b() {}\n```").unwrap(), "fn b() {}");
    assert_eq!(extract_code("<think>\n```rust\nfn thought() {}\n```\n</think>\n```rust\nfn answer() {}\n```").unwrap(), "fn answer() {}");
    assert_eq!(extract_code("pub fn bare() {}").unwrap(), "pub fn bare() {}");
    assert!(extract_code("I do not know.").is_none());
}

#[test]
fn the_shipped_general_tasks_are_twelve_distinct_rust_tasks_with_tests() {
    let g = general();
    assert_eq!(g.len(), 12);
    let ids: std::collections::HashSet<&str> = g.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids.len(), 12);
    assert!(g.iter().all(|t| t.tests.contains("#[test]") && t.instruction.contains("pub ") && t.solution.contains("pub ")));
}

#[tokio::test]
async fn every_reference_solution_of_the_general_tasks_passes_the_validator() {
    let Some(p) = probe_or_skip().await else { return };
    let root = std::env::temp_dir().join(format!("kagent-gen-{}-{:08x}", std::process::id(), rand::random::<u32>()));
    std::fs::create_dir_all(&root).unwrap();
    // Without clippy always; with the machine's clippy too, when it has one (the reference solutions are meant to be clippy clean).
    for with_clippy in [false, true] {
        let Some(toolchain) = real_toolchain(with_clippy) else { continue };
        let env = Env { probe: p.clone(), toolchain: Ok(toolchain), require_clippy: false, compile: Duration::from_secs(120), test: Duration::from_secs(10), memory_mb: 4096, tasks_max: 256, root: root.clone() };
        let said = if with_clippy { "cargo check, clippy and test" } else { "cargo check and test" };
        for t in general() {
            let (o, why) = env.check(0, &t.solution, &t.tests).await;
            assert_eq!((o, why.as_str()), (types::Outcome::Accepted, said), "{} (clippy: {with_clippy}): {why}", t.id);
        }
    }
    let _ = std::fs::remove_dir_all(root);
}

/// 20 held-out tasks (the general ones with a number) and what each model gets right.
struct Case {
    base_heldout: usize,
    trained_heldout: usize,
    base_general: usize,
    trained_general: usize,
}

fn tasks() -> Vec<(String, String, String)> {
    let g = general();
    (0..20).map(|k| (format!("{} (held-out {k})", g[k % 12].instruction), g[k % 12].solution.clone(), g[k % 12].tests.clone())).collect()
}

async fn run_eval(case: Case, try_pipeline: bool, with_base: bool) -> Option<(Rig, String)> {
    let p = probe_or_skip().await?;
    let toolchain = Ok(real_toolchain(false)?);
    let held = tasks();
    let gen = general();
    let answers = {
        let (held, gen) = (held.clone(), gen.clone());
        move |_: u32, req: &ModelRequest| -> anyhow::Result<ModelResponse> {
            let text = req.messages[0].content.clone();
            let trained = !req.model_ref.contains("base");
            let (index, solution, limit) = if let Some(i) = held.iter().position(|h| text.starts_with(&h.0)) {
                (i, held[i].1.clone(), if trained { case.trained_heldout } else { case.base_heldout })
            } else {
                let i = gen.iter().position(|g| text.starts_with(&g.instruction)).expect("a task of the set");
                (i, gen[i].solution.clone(), if trained { case.trained_general } else { case.base_general })
            };
            // The first `limit` tasks of each set are answered right, the others wrongly.
            Ok(ModelResponse { text: if index < limit { format!("```rust\n{solution}\n```") } else { BAD.to_string() }, ..Default::default() })
        }
    };
    let r = rig_with(Scripted::new(answers), super::tests::local_teacher());
    if with_base {
        r.host.refs.lock().unwrap().push(("qwen2.5-coder:7b".into(), "ollama::base".into()));
    }
    r.host.refs.lock().unwrap().push(("kagent/rust-coder-9b-v1".into(), "ollama::kagent/rust-coder-9b-v1".into()));
    let root = r.t.store.root.clone();
    *r.t.validator.lock().unwrap() = Some(Arc::new(Env { probe: p, toolchain, require_clippy: false, compile: Duration::from_secs(120), test: Duration::from_secs(10), memory_mb: 4096, tasks_max: 256, root }));
    let mut c = test_config();
    c.try_pipeline = try_pipeline;
    if try_pipeline {
        c.budget.samples = 20;
    }
    let s = r.t.store.create(&c).unwrap();
    let concepts = ["lifetimes", "channels", "parsing", "testing"];
    let lines: Vec<serde_json::Value> = held.iter().enumerate().map(|(i, h)| json!({"id": format!("h{i}"), "hash": format!("{i:064}"), "concept": concepts[i % 4], "instruction": h.0, "solution": h.1, "tests": h.2})).collect();
    r.t.store.rewrite(&s.id, "heldout.jsonl", &lines).unwrap();
    let gguf = r.host.models.join("kagent/trained/rust-coder-9b-v1/rust-coder-9b-v1.gguf");
    std::fs::create_dir_all(gguf.parent().unwrap()).unwrap();
    std::fs::write(&gguf, b"GGUF").unwrap();
    std::fs::write(gguf.parent().unwrap().join("trained.json"), json!({"name": "rust-coder-9b", "scores": null, "offered": false}).to_string()).unwrap();
    r.host.registered.lock().unwrap().clear();
    r.t.update(&s.id, |st| {
        st.state = RunState::Paused;
        st.stage = Some(Stage::Evaluating);
        st.pause = Some(Pause::new("owner", "test"));
        st.model = Some(ModelResult { dir: gguf.parent().unwrap().display().to_string(), gguf: gguf.display().to_string(), ..Default::default() });
    });
    r.t.resume(&s.id, None).unwrap();
    r.t.wait_idle().await;
    Some((r, s.id))
}

fn gguf_of(r: &Rig) -> std::path::PathBuf {
    r.host.models.join("kagent/trained/rust-coder-9b-v1/rust-coder-9b-v1.gguf")
}

#[tokio::test]
async fn a_model_that_beats_its_base_is_registered_offered_and_its_numbers_are_kept() {
    let Some((r, id)) = run_eval(Case { base_heldout: 6, trained_heldout: 13, base_general: 8, trained_general: 9 }, false, true).await else { return };
    let st = r.t.state(&id).unwrap();
    assert_eq!(st.state, RunState::Done, "{:?} {:?}", st.error, st.pause);
    assert_eq!((st.counts.evaluated, st.counts.to_evaluate), (64, 64));
    let m = st.model.unwrap();
    assert!(m.offered && m.ollama_name.as_deref() == Some("kagent/rust-coder-9b-v1"), "{m:?}");
    assert!(r.host.registered.lock().unwrap().iter().any(|(p, _)| *p == gguf_of(&r)), "it stays registered");
    let eval: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(r.t.store.file(&id, "eval.json")).unwrap()).unwrap();
    assert_eq!((eval["heldout"]["n"].as_u64(), eval["heldout"]["base"].as_u64(), eval["heldout"]["trained"].as_u64()), (Some(20), Some(6), Some(13)));
    assert_eq!((eval["general"]["base"].as_u64(), eval["general"]["trained"].as_u64()), (Some(8), Some(9)));
    assert_eq!(eval["offer"]["offered"], true);
    assert_eq!(eval["heldout"]["perConcept"].as_array().unwrap().len(), 4, "the table is per concept");
    assert_eq!(register::provenance_of(&gguf_of(&r)).unwrap()["offered"], true);
    // The offered model can be given a job: its ref is the runtime's.
    assert_eq!(r.t.offered_ref(&id).unwrap().1, "ollama::kagent/rust-coder-9b-v1");
    // The run's view carries the table for the page.
    assert_eq!(r.t.run_view(&id).unwrap()["eval"]["heldout"]["trained"], 13);
}

#[tokio::test]
async fn a_model_that_does_not_beat_its_base_is_not_registered_and_not_offered_and_the_numbers_still_show() {
    let Some((r, id)) = run_eval(Case { base_heldout: 8, trained_heldout: 8, base_general: 9, trained_general: 9 }, false, true).await else { return };
    let st = r.t.state(&id).unwrap();
    assert_eq!(st.state, RunState::Done);
    let m = st.model.unwrap();
    assert!(!m.offered && m.ollama_name.is_none(), "{m:?}");
    assert!(m.reasons[0].contains("not 5 points better"), "{:?}", m.reasons);
    assert!(r.host.registered.lock().unwrap().is_empty(), "it left the runtime again");
    assert!(gguf_of(&r).is_file(), "the file stays");
    let v = r.t.run_view(&id).unwrap();
    assert_eq!((v["eval"]["heldout"]["base"].as_u64(), v["eval"]["heldout"]["trained"].as_u64()), (Some(8), Some(8)), "the numbers are shown either way");
    let err = r.t.offered_ref(&id).unwrap_err();
    assert!(matches!(err, crate::local_models::pull::Refusal::Conflict(m) if m.contains("not offered")));
}

#[tokio::test]
async fn a_model_that_got_worse_on_the_general_tasks_is_not_offered_even_if_better_on_the_heldout_set() {
    let Some((r, id)) = run_eval(Case { base_heldout: 4, trained_heldout: 16, base_general: 10, trained_general: 6 }, false, true).await else { return };
    let m = r.t.state(&id).unwrap().model.unwrap();
    assert!(!m.offered && m.reasons.iter().any(|x| x.contains("general tasks fell")), "{m:?}");
}

#[tokio::test]
async fn a_try_of_the_pipeline_is_never_offered_and_a_missing_base_stops_the_evaluation_with_the_way_out() {
    let Some((r, id)) = run_eval(Case { base_heldout: 2, trained_heldout: 20, base_general: 6, trained_general: 6 }, true, true).await else { return };
    assert!(!r.t.state(&id).unwrap().model.unwrap().offered);
    assert!(r.t.state(&id).unwrap().model.unwrap().reasons[0].contains("try of the pipeline"));
    let Some((r, id)) = run_eval(Case { base_heldout: 2, trained_heldout: 20, base_general: 6, trained_general: 6 }, false, false).await else { return };
    let st = r.t.state(&id).unwrap();
    assert_eq!(st.state, RunState::Failed);
    assert!(st.error.unwrap().contains("ollama pull qwen2.5-coder:7b"));
    assert_eq!(r.teacher.count(), 0, "nothing was asked");
}

#[tokio::test]
async fn a_resumed_evaluation_asks_nothing_it_already_has() {
    let Some((r, id)) = run_eval(Case { base_heldout: 6, trained_heldout: 13, base_general: 8, trained_general: 9 }, false, true).await else { return };
    let calls = r.teacher.count();
    assert_eq!(calls, 64);
    r.t.update(&id, |s| {
        s.state = RunState::Paused;
        s.stage = Some(Stage::Evaluating);
        s.pause = Some(Pause::new("owner", "again"));
    });
    r.t.resume(&id, None).unwrap();
    r.t.wait_idle().await;
    assert_eq!(r.teacher.count(), calls);
    assert_eq!(r.t.state(&id).unwrap().state, RunState::Done);
}
