//! docs/specs/whats-new.md section 4 in the loop, with the scripted model: "what is new" asked in English and in Slovenian is
//! answered from the loaded skill (the shipped list, byte for byte), its short line is in the skills index within the budget, and no
//! web tool is called. The model is scripted: this proves the path (the index names the skill, `load_skill` gives the file), not that
//! a real model chooses it; the gated scenario with a local model does that.

mod common;
use common::*;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::agent::{Agent, AgentDeps};
use kagent_core::model::ModelResponse;
use kagent_core::permission::{PermissionBroker, PermissionEngine, PermissionMode};
use kagent_core::protocol::{Role, ToolCall, TurnStatus, Via};
use kagent_core::skills::{LoadSkill, SkillCounter, SkillLibrary, SkillRoot, SkillSource};
use kagent_core::tool::{Tool, ToolContext, ToolContract, ToolOutput, ToolRegistry};
use serde_json::{json, Value};

/// A web tool that counts its calls: none may happen.
struct Web(ToolContract, Arc<AtomicUsize>);

#[async_trait]
impl Tool for Web {
    fn contract(&self) -> &ToolContract {
        &self.0
    }
    async fn call(&self, _input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(ToolOutput::ok("a web page"))
    }
}

fn shipped() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills")
}

fn library() -> Arc<RwLock<SkillLibrary>> {
    Arc::new(RwLock::new(SkillLibrary::scan(&[SkillRoot { path: shipped(), source: SkillSource::Bundled }], &[])))
}

fn list_text() -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/WHATS-NEW.md")).unwrap()
}

#[test]
fn the_short_line_of_the_skill_is_in_the_index_within_the_budget_and_no_skill_is_pushed_out() {
    let index = library().read().unwrap().index(3000);
    let line = index.lines().find(|l| l.starts_with("- whats-new: ")).unwrap_or_else(|| panic!("no line for whats-new: {index}"));
    assert!(line.contains("kaj je novega") && line.contains("v0.0.3"), "{line}");
    assert!(!index.contains("Also available"), "every shipped skill keeps its line within 3000 characters ({} used): {index}", index.chars().count());
    assert!(index.chars().count() < 3000, "{}", index.chars().count());
}

#[tokio::test]
async fn what_is_new_in_english_and_in_slovenian_is_answered_from_the_loaded_file_and_no_web_tool_runs() {
    let library = library();
    let usage = tempfile::tempdir().unwrap();
    let counter = Arc::new(SkillCounter::load(usage.path().join("usage.json")));
    let web_calls = Arc::new(AtomicUsize::new(0));
    let file = list_text();
    let body = file.trim().to_string();
    for question in ["What is new in KAgent?", "Kaj je novega v KAgentu?"] {
        let dir = tempfile::tempdir().unwrap();
        let store = kagent_core::session::SessionStore::new(dir.path()).unwrap();
        let session = store.create("t").await.unwrap().id;
        let call = ModelResponse { tool_calls: vec![ToolCall { id: "c1".into(), name: "load_skill".into(), input: json!({"name": "whats-new"}) }], ..Default::default() };
        let answer = ModelResponse { text: "KAgent v0.0.3: ...".into(), ..Default::default() };
        let model = ScriptedModel::new(vec![call, answer]);
        let (etx, _erx) = tokio::sync::broadcast::channel(256);
        let mut tools = ToolRegistry::new();
        tools.register(Arc::new(LoadSkill::new(library.clone(), counter.clone())));
        for name in ["web_search", "web_fetch"] {
            tools.register(Arc::new(Web(ToolContract::read_only(name, "the web", json!({"type": "object"})), web_calls.clone())));
        }
        let mut cfg = config();
        cfg.session_prompt = library.read().unwrap().index(3000).into();
        let agent = Agent::new(AgentDeps {
            services: None,
            hooks: None,
            audit: None,
            model: Arc::new(model.clone()),
            tools: Arc::new(tools),
            permissions: Arc::new(PermissionEngine::new(PermissionMode::Ask, vec![])),
            broker: PermissionBroker::new(etx.clone(), Duration::from_secs(60)),
            store: store.clone(),
            events: etx,
            config: Arc::new(move |_| cfg.clone()),
            on_rules_changed: None,
        });
        agent.send(&session, question.into(), Via::Text).await.unwrap();
        assert_eq!(agent.wait_idle(&session).await.status, TurnStatus::Completed, "{question}");
        let requests = model.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 2, "one call to load the skill, one answer");
        let result = requests[1].iter().rev().find(|m| m.role == Role::Tool).unwrap_or_else(|| panic!("no tool result in the second request"));
        assert!(!result.is_error, "{}", result.content);
        assert!(result.content.ends_with(&body), "{question}: the whole file, as shipped");
        assert!(result.content.contains("KAgent v0.0.3") && result.content.contains("not in my list"), "{question}: the version and the rule of the missing item");
        assert!(model.declared.lock().unwrap()[0].contains(&"load_skill".to_string()), "the model is offered the loader");
    }
    assert_eq!(web_calls.load(Ordering::SeqCst), 0, "no web tool was called");
    assert_eq!(counter.get("whats-new").map(|u| u.uses), Some(2), "both loads counted");
}
