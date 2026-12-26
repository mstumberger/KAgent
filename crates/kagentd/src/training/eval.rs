//! The evaluation stage (training.md section 12): the base and the trained model answer the same held-out tasks and a few general ones through
//! the local runtime; every answer is checked by the SAME validator. The numbers are shown, and the model is offered only by the rule of `scores`.

use std::sync::Arc;

use kagent_core::model::{ModelOptions, ModelRequest};
use kagent_core::protocol::Message;
use serde::Deserialize;
use serde_json::json;

use super::driver::StageEnd;
use super::scores::{self, Row};
use super::types::{Outcome, Pause};
use super::{Live, Training};

const GENERAL: &str = include_str!("data/general.json");
const SYSTEM: &str = "You write correct, idiomatic Rust. Answer with one complete source file in a ```rust fence and nothing else of importance. Use the standard library only, no external crate. Do not write tests: they are added to your file.";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Task {
    pub id: String,
    pub concept: String,
    pub instruction: String,
    /// The reference solution: the tests check that every shipped task is solvable; a dataset row equal to it is dropped (training.md
    /// section 18.4).
    pub solution: String,
    pub tests: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GeneralFile {
    #[allow(dead_code)] // the shape of the file
    schema_version: u32,
    tasks: Vec<Task>,
}

pub fn general() -> Vec<Task> {
    serde_json::from_str::<GeneralFile>(GENERAL).map(|f| f.tasks).unwrap_or_default()
}

#[derive(Debug, Clone, Deserialize)]
struct Held {
    id: String,
    concept: String,
    instruction: String,
    tests: String,
}

/// The code of an answer: the last fenced block that has a function in it (a model that thinks aloud may fence things before its answer).
pub fn extract_code(answer: &str) -> Option<String> {
    let mut text = answer.to_string();
    while let (Some(a), Some(b)) = (text.find("<think>"), text.find("</think>")) {
        if a < b {
            text.replace_range(a..b + "</think>".len(), "");
        } else {
            break;
        }
    }
    let mut blocks = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("```") {
        let after = &rest[start + 3..];
        let Some(end) = after.find("```") else { break };
        let body = &after[..end];
        let body = body.split_once('\n').map_or(body, |(first, tail)| if first.trim().chars().all(|c| c.is_ascii_alphanumeric()) { tail } else { body });
        blocks.push(body.trim().to_string());
        rest = &after[end + 3..];
    }
    let pick = blocks.iter().rev().find(|b| b.contains("fn ") || b.contains("struct ") || b.contains("impl ")).cloned();
    pick.or_else(|| (blocks.is_empty() && text.contains("fn ")).then(|| text.trim().to_string()))
}

fn prompt(instruction: &str) -> String {
    format!("{instruction}\n\nAnswer with one complete Rust source file in a ```rust fence.")
}

pub(super) async fn run(hub: &Arc<Training>, live: &Arc<Live>, id: &str) -> StageEnd {
    let Some(config) = hub.store.config(id) else { return StageEnd::Fail("the run has no config".into()) };
    let Some(student) = super::students::find(&config.student) else { return StageEnd::Fail(format!("{} is not in the list of bases", config.student)) };
    let Some(model) = hub.state(id).and_then(|s| s.model) else { return StageEnd::Fail("the run made no model to evaluate".into()) };
    let env = hub.validator_env().await;
    if let Some((kind, why)) = env.unavailable() {
        return StageEnd::Pause(Pause::new(kind, why));
    }
    if let Some(p) = hub.gate(&config, &student, false).await {
        return StageEnd::Pause(p);
    }
    // A router model named as the student first, else its Ollama tag (local-models.md section 13C.5).
    let Some(base_ref) = hub.host.ref_of(&student.id).or_else(|| hub.host.ref_of(&student.ollama)) else {
        return StageEnd::Fail(format!("the base model {} is not in the local runtime: add its GGUF to the library as {}.gguf, or run ollama pull {}, then Resume", student.name, student.id, student.ollama));
    };
    let gguf = std::path::PathBuf::from(&model.gguf);
    let trained_ref = match model.ollama_name.as_deref().and_then(|n| hub.host.ref_of(n)) {
        Some(r) => r,
        None => {
            let name = format!("kagent/{}", gguf.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
            match hub.host.register(&gguf, &name).await {
                Ok(r) => {
                    hub.update(id, |s| {
                        if let Some(m) = s.model.as_mut() {
                            m.ollama_name = Some(r.name.clone());
                        }
                    });
                    r.model_ref
                }
                Err(e) => return StageEnd::Fail(format!("the trained model could not be registered with the local runtime for the test: {e}")),
            }
        }
    };
    let held: Vec<Held> = hub.store.read_lines(id, "heldout.jsonl");
    let tasks: Vec<(&str, String, String, String, String)> = held.iter().map(|h| ("heldout", h.id.clone(), h.concept.clone(), h.instruction.clone(), h.tests.clone())).chain(general().into_iter().map(|t| ("general", t.id, t.concept, t.instruction, t.tests))).collect();
    let mut rows: Vec<Row> = hub.store.read_lines(id, "eval_rows.jsonl");
    let total = (tasks.len() * 2) as u32;
    hub.update(id, |s| (s.counts.evaluated, s.counts.to_evaluate) = (rows.len() as u32, total));
    for (which, model_ref) in [("base", &base_ref), ("trained", &trained_ref)] {
        for (set, task, concept, instruction, tests) in &tasks {
            if rows.iter().any(|r| r.model == which && r.set == *set && r.task == *task) {
                continue;
            }
            if live.halt.is_cancelled() {
                return StageEnd::Halt;
            }
            let req = ModelRequest { model_ref: model_ref.clone(), system: SYSTEM.into(), messages: vec![Message::user(prompt(instruction))], tools: Vec::new(), options: ModelOptions { max_output_tokens: Some(2048), temperature: Some(0.0), keep_alive: Some("30s".into()), ..Default::default() }, layout: Default::default() };
            let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
            let answer = tokio::select! {
                a = hub.client.complete(req, tx, live.kill.child_token()) => a,
                _ = live.kill.cancelled() => return StageEnd::Halt,
            };
            let answer = match answer {
                Ok(a) => a,
                Err(e) => return StageEnd::Fail(format!("the {which} model did not answer: {e:#}")),
            };
            let (pass, reason) = match extract_code(&answer.text) {
                None => (false, "no code in the answer".to_string()),
                Some(code) => match env.check(0, &code, tests).await {
                    (Outcome::Accepted, _) => (true, String::new()),
                    (Outcome::Rejected, why) => (false, why),
                    (Outcome::Skipped, why) => return StageEnd::Fail(format!("an answer could not be checked: {why}")),
                },
            };
            let row = Row { model: which.into(), set: (*set).into(), task: task.clone(), concept: concept.clone(), pass, reason };
            let _ = hub.store.append(id, "eval_rows.jsonl", &row);
            rows.push(row);
            hub.update(id, |s| s.counts.evaluated = rows.len() as u32);
        }
    }
    finish(hub, id, &config, &student.ollama, &rows, &gguf).await
}

async fn finish(hub: &Arc<Training>, id: &str, config: &super::types::RunConfig, base: &str, rows: &[Row], gguf: &std::path::Path) -> StageEnd {
    let offer = scores::decide(rows, config.try_pipeline);
    let mut report = scores::report(rows);
    report["offer"] = json!({"offered": offer.offered, "reasons": offer.reasons});
    report["baseModel"] = json!(base);
    let _ = super::store::write_atomic(&hub.store.file(id, "eval.json"), &serde_json::to_string_pretty(&report).unwrap_or_default());
    match hub.host.models_root().and_then(|root| super::register::record_scores(&root, gguf, json!({"heldout": report["heldout"], "general": report["general"]}), offer.offered)) {
        Ok(()) => {}
        Err(why) => hub.store.log(id, &format!("the scores could not be written next to the model: {why}")),
    }
    if !offer.offered {
        // Not better than its base: it leaves the runtime again (the file stays, tagged "trained here").
        if let Err(e) = hub.host.unregister(gguf).await {
            hub.store.log(id, &format!("the model could not be unregistered: {e}"));
        }
    }
    hub.update(id, |s| {
        if let Some(m) = s.model.as_mut() {
            m.offered = offer.offered;
            m.reasons = offer.reasons.clone();
            if !offer.offered {
                m.ollama_name = None;
            }
        }
    });
    hub.store.log(id, &format!("evaluation: {}", offer.reasons.join("; ")));
    StageEnd::Done
}
