//! context.md section 10: the prompt of a turn follows what its conversation leaves out: no rule, no topic and no line of the code graph
//! for a tool the request does not declare, and no what's-new rule without its skill.

use std::sync::OnceLock;

use kagent_core::agent::TurnContext;
use kagent_core::session::context_off::ContextOff;

use kagent_providers::ProviderStore;

use super::*;
use crate::settings::Settings;
use crate::prompt::{CODE_GRAPH_RULE, SEARCH_RULE, WHATS_NEW_RULE};

const TOPIC_WEB: &str = "the web: search and pages";
const TOPIC_DOCS: &str = "the tools of docs";

#[tokio::test]
async fn the_prompt_names_nothing_of_what_the_turn_leaves_out() {
    let dir = tempfile::tempdir().unwrap();
    let graph = crate::code_graph::tests::rig();
    let project = graph.project("acme");
    let (events, _) = tokio::sync::broadcast::channel(16);
    let mut settings = Settings::defaults();
    settings.tool_groups = Vec::new();
    settings.patch(serde_json::json!({"tools": {"declare": "core"}})).unwrap();
    let settings = Arc::new(RwLock::new(settings));
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let names = ["system_info", "load_skill", "web_search", "web_fetch", "mcp__docs__search", "terminal"];
    let config = TurnConfig {
        settings: settings.clone(),
        providers,
        machine: crate::machine::MachineSnapshot::with(Arc::new(|| Box::pin(async { serde_json::json!({}) })), crate::machine::MAX_AGE).await,
        skills: Arc::new(crate::skills::SkillHub::new(&[], &[], events.clone(), dir.path().join("skill-usage.json"))),
        memory: Arc::new(memory::MemoryHub::new(memory::MemoryStore::new(dir.path().join("memory")), dir.path().join("sessions"), Arc::new(OnceLock::from(settings)), events)),
        tool_index: names.iter().map(|n| (n.to_string(), kagent_core::tools::group_of(n))).collect(),
        code_graph: Some(graph.graph.clone()),
    };
    let text = |off: ContextOff| {
        let built = config.build(TurnContext { session_id: "s".into(), project: Some(project.clone()), off, estimate: true, ..Default::default() });
        format!("{}\n{}", built.system_prompt.into_string(), built.session_prompt.into_string())
    };
    let one = |s: &str| vec![s.to_string()];
    let all = text(ContextOff::default());
    for part in [SEARCH_RULE, WHATS_NEW_RULE, CODE_GRAPH_RULE, TOPIC_WEB, TOPIC_DOCS] {
        assert!(all.contains(part), "{part} is in the prompt of a turn that leaves nothing out");
    }
    for (off, gone) in [
        (ContextOff { tool_groups: one("web"), ..Default::default() }, &[SEARCH_RULE, TOPIC_WEB][..]),
        (ContextOff { tools: one("web_search"), ..Default::default() }, &[SEARCH_RULE]),
        (ContextOff { mcp_servers: one("docs"), ..Default::default() }, &[TOPIC_DOCS]),
        (ContextOff { mcp_servers: one("code-graph"), ..Default::default() }, &[CODE_GRAPH_RULE]),
        (ContextOff { tools: one("load_skill"), ..Default::default() }, &[WHATS_NEW_RULE]),
        (ContextOff { skills: one("whats-new"), ..Default::default() }, &[WHATS_NEW_RULE]),
    ] {
        let prompt = text(off.clone());
        for part in [SEARCH_RULE, WHATS_NEW_RULE, CODE_GRAPH_RULE, TOPIC_WEB, TOPIC_DOCS] {
            assert_eq!(prompt.contains(part), !gone.contains(&part), "{off:?}: {part}");
        }
    }
}
