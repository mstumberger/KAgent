//! What is kept of a real worker's first request (workflows.md sections 33.3 and 33.4): the system text is built by the daemon's own
//! prompt builder and the agent's turn loop, the memory, the recalled note and the project's notes are real blocks, and none of them,
//! nor the machine's identity, reaches the disk or the archive.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kagent_core::agent::children::ChildMemory;
use kagent_core::agent::recalled::{Recall, RecalledMemory};
use kagent_core::agent::AgentConfig;
use kagent_core::tool::ToolServices;
use serde_json::json;

use super::super::{build, Sources};
use crate::memory::recall::prompt_block;
use crate::runs::tests::{rig_configured, Hang};

const PLANTED: [&str; 11] = ["ferns on fridays", "stairs by the printer", "NOTES-OF-THE-PROJECT", "PERSONA-NAME", "OWNER-ADDRESS", "hostname-planted", "login-planted", "cpu-planted", "SKILL-OF-THE-OWNER", "kgt-planted-Zq9", "Project: /"];

struct Memory(String);

impl ChildMemory for Memory {
    fn subagent_block(&self, _: Option<&str>, _: &str, _: usize) -> String {
        self.0.clone()
    }

    fn coder_block(&self, _: Option<&str>, _: &str) -> String {
        String::new()
    }
}

struct Recalled(Mutex<bool>);

impl Recall for Recalled {
    fn take(&self, _: &str) -> Vec<RecalledMemory> {
        vec![RecalledMemory { name: "printer".into(), body: "stairs by the printer".into() }]
    }

    fn allowed(&self, _: &str, _: &str) -> bool {
        *self.0.lock().unwrap()
    }
}

fn config() -> AgentConfig {
    let machine = json!({"hostname": "hostname-planted", "user": "login-planted", "cpu": {"model": "cpu-planted", "logicalCores": 8}});
    let block = prompt_block("The owner waters the ferns on fridays.", "", &[]);
    let index = "\nSkills (call load_skill with the name before using one):\n- SKILL-OF-THE-OWNER: a skill\n";
    let input = crate::prompt::PromptInput {
        persona_name: "PERSONA-NAME",
        address: "OWNER-ADDRESS",
        language: "en",
        machine: &machine,
        tool_names: &[],
        skills_index: index,
        memory_block: &block,
        memory_rule: true,
        permission_mode: "ask",
        now: chrono::Local::now(),
        brain: "",
        declare_core: false,
        whats_new: true,
    };
    AgentConfig { model_ref: "fake::m".into(), system_prompt: crate::prompt::build(&input).into(), session_prompt: crate::prompt::session(&input), max_iterations: 4, options: Default::default(), privilege: Default::default(), context_tokens: 0, fallback_model_ref: String::new(), fallback_context_tokens: 0, fallback_max_output: None }
}

#[tokio::test]
async fn a_workers_identity_memory_and_project_notes_reach_neither_the_disk_nor_the_archive() {
    let journal_dir = tempfile::tempdir().unwrap();
    let journal = Arc::new(kagent_core::journal::ChangeJournal::new(journal_dir.path().join("changes")).unwrap());
    let services = Arc::new(ToolServices::new(journal, Arc::new(kagent_core::tools::privop::PrivClient::with_path("/nonexistent/kagent-priv"))));
    *services.redact.write().unwrap() = Some(Arc::new(|t: &str| t.replace("kgt-planted-Zq9", "<redacted>")));
    let (runs, dir) = rig_configured(Arc::new(Hang), &[], config(), Some(services));
    let engine = runs.engine.clone();
    let agent = engine.agent();
    agent.set_child_memory(Arc::new(Memory(prompt_block("The owner waters the ferns on fridays.", "", &[]))));
    agent.set_recall(Arc::new(Recalled(Mutex::new(true))));
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("AGENTS.md"), "NOTES-OF-THE-PROJECT\n").unwrap();
    let body = json!({"workflow": "plan-only", "project": project.to_string_lossy(), "goal": "plan with kgt-planted-Zq9"});
    let run = crate::runs::http::start(&engine, &body, true).await.unwrap();
    let folder = engine.run_folder(&run.id).join("prompts");
    let kept = || std::fs::read_dir(&folder).into_iter().flatten().flatten().find(|e| e.path().extension().is_some_and(|x| x == "json")).map(|e| std::fs::read_to_string(e.path()).unwrap());
    let mut at_rest = None;
    for _ in 0..400 {
        at_rest = kept();
        if at_rest.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let at_rest = at_rest.expect("the planner's request is kept");
    assert!(at_rest.contains("You are a subagent.") && at_rest.contains("Your job:"), "the worker's own part: {at_rest}");
    for words in PLANTED {
        assert!(!at_rest.contains(words), "\"{words}\" is on the disk: {at_rest}");
    }
    let run = engine.get(&run.id).unwrap();
    let store = agent.store();
    let sources = Sources { run_dir: &engine.run_folder(&run.id), sessions: store, redact: None, secrets: vec![], identity: Default::default(), now: chrono::Utc::now() };
    let entries = build(&run, sources).await.unwrap();
    let raw = String::from_utf8_lossy(&super::super::tar::tests::gunzip(&super::super::tar::pack(&entries, 0).unwrap())).into_owned();
    for words in PLANTED.into_iter().filter(|w| !["kgt-planted-Zq9", "Project: /"].contains(w)) {
        assert!(!raw.contains(words), "\"{words}\" is in the archive");
    }
    for name in ["identity", "memory", "project", "skills"] {
        assert!(raw.contains(&format!("\"what\": \"{name}\"")), "{name} is named in leftOut");
    }
    engine.stop_run(&run.id).await.unwrap();
}
