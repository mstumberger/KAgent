//! context.md section 8: the system text is put together by one function, and the bytes sent to the model are those of before it was.
//! Each case spells the expected string out as the old assembly wrote it: the static prompt, the sentence of the note mark, the
//! session's part, the folder's block, a skill's block and the plan block.

mod common;
use common::*;

use std::sync::{Arc, Mutex};

use kagent_core::agent::declare::Declare;
use kagent_core::agent::note_mark::system_line;
use kagent_core::agent::project::{agents_md, block};
use kagent_core::agent::{AgentConfig, TurnOpts};
use kagent_core::model::ModelResponse;
use kagent_core::protocol::Via;

const STATIC: &str = "STATIC PROMPT.\n";
const SESSION: &str = "Today: Saturday 2026-12-12.\n";
const SKILL: &str = "\nSkill 'x' (the user asked for it with /x): follow these instructions for this request.\nbody\n";

fn cfg() -> AgentConfig {
    AgentConfig { context_tokens: 131_072, system_prompt: STATIC.into(), session_prompt: SESSION.into(), ..config() }
}

fn script() -> ScriptedModel {
    ScriptedModel::new(vec![ModelResponse { text: "ok".into(), ..Default::default() }])
}

async fn plain() -> Rig {
    rig_with(script(), Arc::new(Mutex::new(Spans::default())), cfg()).await
}

/// One turn, then the system text and the static length of its request against `STATIC`, the mark, then `rest`.
async fn check(r: &Rig, opts: TurnOpts, rest: &str) {
    r.agent.send_with(&r.session, "hello".into(), Via::Text, opts).await.unwrap();
    r.agent.wait_idle(&r.session).await;
    let mark = system_line(&r.agent.note_mark(&r.session));
    assert_eq!(r.model.systems.lock().unwrap()[0], format!("{STATIC}{mark}{rest}"));
    assert_eq!(r.model.layouts.lock().unwrap()[0].system_static, STATIC.len());
}

#[tokio::test]
async fn a_plain_chat_and_core_tools() {
    check(&plain().await, TurnOpts::default(), SESSION).await;
    let core = rig_search(script(), Arc::new(Mutex::new(Spans::default())), cfg()).await;
    core.agent.set_declare_source(Arc::new(|| Declare::Core));
    check(&core, TurnOpts::default(), SESSION).await;
}

#[tokio::test]
async fn a_folder_with_agents_md_and_a_named_skill() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("AGENTS.md"), "Run the tests first.\n").unwrap();
    let path = dir.path().to_string_lossy().to_string();
    let r = plain().await;
    r.agent.set_project(&r.session, Some(path.clone())).await.unwrap();
    let folder = block(&path, &agents_md(dir.path()).await);
    check(&r, TurnOpts { system_suffix: Some(SKILL.into()), ..Default::default() }, &format!("{SESSION}{folder}{SKILL}")).await;
}

#[tokio::test]
async fn plan_mode_and_an_approved_plan() {
    let r = plain().await;
    r.agent.set_planning(&r.session, true).await.unwrap();
    check(&r, TurnOpts::default(), &format!("{SESSION}{}", kagent_core::plan::PLAN_PROMPT)).await;
    let plans = tempfile::tempdir().unwrap();
    let r = plain().await;
    r.agent.set_planning(&r.session, true).await.unwrap();
    let plan = r.agent.approve_plan(&r.session, plans.path(), "1. do it").await.unwrap();
    check(&r, TurnOpts::default(), &format!("{SESSION}{}", kagent_core::plan::approved_prompt(&plan.text))).await;
}
