//! Every tool that changes something is listed as signed or as plain for a phone (`tools_pinned.txt`), as the route walk lists every route:
//! a new tool, or a new action of one, that nobody decided about fails here. Each listed call is judged by the tool's own `assess`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use kagent_core::agent::hooks::protect;
use kagent_core::tool::{Tool, ToolRegistry};
use serde_json::{json, Value};

use super::tests_tools::{is_signed, the_window_is_as_before};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Class {
    Signed,
    Plain,
    Reads,
}

struct Row {
    class: Class,
    tool: String,
    input: Value,
}

fn rows() -> Vec<Row> {
    let config = protect::dirs().0.to_string_lossy().to_string();
    let lines = include_str!("tools_pinned.txt").lines().filter(|l| !l.starts_with('#') && !l.is_empty());
    lines
        .map(|line| {
            let parts: Vec<&str> = line.splitn(4, " | ").collect();
            let [class, tool, input, why] = parts[..] else { panic!("four columns: {line}") };
            assert!(why.len() > 5, "say why: {line}");
            let input = input.replace("<skill>", "<config>/skills/x/SKILL.md").replace("<config>", &config);
            let class = match class {
                "signed" => Class::Signed,
                "plain" => Class::Plain,
                "reads" => Class::Reads,
                _ => panic!("signed, plain or reads: {line}"),
            };
            Row { class, tool: tool.into(), input: serde_json::from_str(&input).unwrap_or_else(|e| panic!("{line}: {e}")) }
        })
        .collect()
}

/// The registry of the daemon, with the tools that need a service of their own.
async fn every_tool(dir: &std::path::Path) -> (ToolRegistry, crate::home::tool_tests::Rig) {
    let mut tools = crate::tool_catalog::full_registry(dir);
    let house = crate::home::tool_tests::rig(true).await;
    tools.register(Arc::new(crate::home::tool::HomeTool::new(house.home.clone())));
    tools.register(Arc::new(crate::kube::tool::KubeTool::new(crate::kube::Kube::new(Default::default()))));
    tools.register(Arc::new(crate::tracker::tool::TimeTool::new(Default::default())));
    tools.register(Arc::new(crate::markets::tool::MarketTool::new(Default::default())));
    tools.register(Arc::new(crate::secret_request::tests::run_tool().await));
    (tools, house)
}

#[tokio::test]
async fn every_tool_that_changes_something_is_listed_and_judged_so() {
    let dir = tempfile::tempdir().unwrap();
    let (tools, _house) = every_tool(dir.path()).await;
    // The one of the registry has no settings to look at.
    let settings: Arc<dyn Tool> = Arc::new(crate::settings_tool::tests::with_a_host());
    let mut listed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut wrong = Vec::new();
    for row in rows() {
        let Some(mut tool) = tools.get(&row.tool) else { panic!("no tool {} any more", row.tool) };
        if row.tool == "settings" {
            tool = settings.clone();
        }
        if row.tool == "home" {
            tool.prime(&row.input).await;
        }
        let a = tool.assess(&row.input);
        let is = match (a.read_only, is_signed(&row.tool, &a).await) {
            (true, _) => Class::Reads,
            (false, true) => Class::Signed,
            (false, false) => Class::Plain,
        };
        if is != row.class {
            wrong.push(format!("{} {}: {is:?}, not {:?}", row.tool, row.input, row.class));
        }
        the_window_is_as_before(&row.tool, &a);
        listed.entry(row.tool).or_default().insert(row.input["action"].as_str().unwrap_or_default().into());
    }
    assert!(wrong.is_empty(), "not as listed:\n{}", wrong.join("\n"));

    let nobody = |tool: &str, action: &str| !listed.get(tool).is_some_and(|actions| actions.contains(action));
    let mut undecided = Vec::new();
    for contract in tools.contracts() {
        let (name, tool) = (&contract.name, tools.get(&contract.name).unwrap());
        let actions = contract.input_schema["properties"]["action"]["enum"].as_array().cloned().unwrap_or_default();
        let actions: Vec<&str> = actions.iter().filter_map(Value::as_str).collect();
        if actions.is_empty() {
            if !tool.assess(&json!({})).read_only && !listed.contains_key(name) {
                undecided.push(name.clone());
            }
            continue;
        }
        for action in actions {
            if !tool.assess(&json!({"action": action})).read_only && nobody(name, action) {
                undecided.push(format!("{name} {action}"));
            }
        }
    }
    assert!(undecided.is_empty(), "give each a row in tools_pinned.txt (remote.md section 9.2):\n{}", undecided.join("\n"));
}
