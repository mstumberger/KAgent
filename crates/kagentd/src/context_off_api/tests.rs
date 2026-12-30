use std::path::Path;

use kagent_core::agent::declare::Declare;

use super::*;
use crate::tool_catalog::tests::agent_over;

fn known() -> Known {
    let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect();
    Known { tools: set(&["web_fetch", "shell", "ask_owner", "mcp__docs__search"]), servers: set(&["off-server"]), skills: set(&["alpha"]), memories: set(&["printer"]) }
}

#[test]
fn every_name_is_checked_and_a_saved_one_stays_accepted() {
    let ok = json!({"toolGroups": ["web"], "mcpServers": ["docs", "off-server"], "tools": ["shell", "mcp__docs__search"], "skills": ["alpha"], "memories": ["printer"]});
    assert!(checked(ok, &ContextOff::default(), &known()).is_ok());
    for (body, says) in [
        (json!({"toolGroups": ["webb"]}), "unknown tool group 'webb'"),
        (json!({"toolGroups": ["mcp__docs"]}), "unknown tool group 'mcp__docs'"),
        (json!({"mcpServers": ["gone"]}), "unknown MCP server 'gone'"),
        (json!({"tools": ["rm"]}), "unknown tool 'rm'"),
        (json!({"skills": ["beta"]}), "unknown skill 'beta'"),
        (json!({"memories": ["gone-memory"]}), "unknown memory 'gone-memory'"),
    ] {
        assert_eq!(checked(body, &ContextOff::default(), &known()), Err(says.to_string()));
    }
    assert!(checked(json!({"group": []}), &ContextOff::default(), &known()).is_err(), "an unknown key");
    let saved = ContextOff { mcp_servers: vec!["gone".into()], skills: vec!["beta".into()], memories: vec!["gone-memory".into()], ..Default::default() };
    assert!(checked(json!({"mcpServers": ["gone"], "skills": ["beta"], "memories": ["gone-memory"]}), &saved, &known()).is_ok());
}

#[tokio::test]
async fn the_route_saves_answers_all_four_lists_and_refuses_with_a_reason() {
    let dir = tempfile::tempdir().unwrap();
    let (agent, session) = agent_over(crate::tool_catalog::full_registry(dir.path()), dir.path(), Declare::All).await;
    let got = replace(&agent, &session, json!({"toolGroups": ["web"]}), &known()).await.unwrap();
    assert_eq!(got, json!({"toolGroups": ["web"], "mcpServers": [], "tools": [], "skills": [], "memories": []}));
    assert_eq!(agent.store().meta(&session).await.unwrap().context_off.unwrap().tool_groups, ["web"]);
    let status = |e: HttpError| (e.0, e.2);
    let (code, why) = status(replace(&agent, &session, json!({"tools": ["ask_owner"]}), &known()).await.unwrap_err());
    assert!(code == StatusCode::BAD_REQUEST && why.contains("ask_owner"), "{why}");
    let (code, _) = status(replace(&agent, "nope", json!({}), &known()).await.unwrap_err());
    assert_eq!(code, StatusCode::NOT_FOUND);
    assert_eq!(http_error(LeftOutError::Running).0, StatusCode::CONFLICT, "during a turn (the loop's own test starts one)");
    assert_eq!(replace(&agent, &session, json!({}), &known()).await.unwrap()["toolGroups"], json!([]), "put back");
}

/// Every production `.rs` file under `dir` that holds `what`.
fn files_with(dir: &Path, what: &str, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() && name != "tests" {
            files_with(&path, what, out);
        } else if path.is_file() && name.ends_with(".rs") && !name.contains("test") && std::fs::read_to_string(&path).unwrap().contains(what) {
            out.push(name);
        }
    }
}

/// Only the owner changes what is left out: no tool takes the field, and one route calls the one writer.
#[test]
fn no_tool_writes_the_field() {
    let dir = tempfile::tempdir().unwrap();
    for contract in crate::tool_catalog::full_registry(dir.path()).contracts() {
        let schema = contract.input_schema.to_string();
        assert!(!schema.contains("contextOff") && !schema.contains("context_off"), "{}", contract.name);
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let found = |what: &str| {
        let mut files = Vec::new();
        files_with(crates, what, &mut files);
        files.sort();
        files
    };
    assert_eq!(found("set_context_off("), ["context_off_api.rs", "left_out.rs"]);
    // Only a run of a scheduled task adds to the list of its own session (automations.md section 1).
    assert_eq!(found("add_context_off("), ["agent.rs", "left_out.rs"]);
    // Nor is the field written past the one setter: by assignment, through a borrow, or in a literal (`None` is a new conversation).
    assert_eq!(found("context_off = "), ["context_off.rs", "fork.rs", "left_out.rs"], "its own test, the copy of a fork, the setter's way back");
    assert_eq!(found("&mut meta.context_off"), ["left_out.rs"], "the setter");
    assert_eq!(found("context_off.insert("), Vec::<String>::new());
    assert_eq!(found("context_off.get_or_insert"), Vec::<String>::new());
    assert_eq!(found("context_off: Some("), Vec::<String>::new());
}
