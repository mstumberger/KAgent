//! `time` under a project's rule (routes.md section 12.12.6): a turn that may not receive project `kagent` (its folder ruled) gets its
//! hours under one withheld entry, never the project's name or its ticket key; a turn the rule allows, and a call with no rules, get all.

use std::sync::OnceLock;

use kagent_core::content_rule::{ContentGate, ContentRules, TurnScope};
use kagent_core::tool::{Tool, ToolContext, ToolServices};
use serde_json::json;

use super::attend::rig;
use super::super::tool::TimeTool;
use super::super::withhold::WITHHELD;
use super::*;

/// `folder` allows only `local::m`.
struct Ruled(String);
impl ContentGate for Ruled {
    fn allows(&self, project: &str, scope: &TurnScope) -> bool {
        project != self.0 || (!scope.refs.is_empty() && scope.refs.iter().all(|r| r == "local::m"))
    }
    fn restricts(&self, project: &str) -> bool {
        project == self.0
    }
}

fn ctx(dir: &std::path::Path, rules: Option<Arc<ContentRules>>) -> ToolContext {
    let journal = Arc::new(kagent_core::journal::ChangeJournal::new(dir.join("changes")).unwrap());
    let services = Arc::new(ToolServices::new(journal, Arc::new(kagent_core::tools::privop::PrivClient::with_path("/nonexistent/kagent-priv"))));
    *services.content.write().unwrap() = rules;
    let mut ctx = ToolContext::standalone(std::time::Duration::from_secs(5), 24_000);
    ctx.services = Some(services);
    ctx.session_id = "s".into();
    ctx
}

#[tokio::test]
async fn a_ruled_projects_name_and_ticket_are_withheld_from_a_turn_its_rule_does_not_allow() {
    let mut r = rig(json!({}));
    r.work(30, at("jetbrains-idea", "kagent \u{2013} main.rs")).await;
    let cell: Arc<OnceLock<Arc<Tracker>>> = Default::default();
    let _ = cell.set(r.t.clone());
    let tool = TimeTool::new(cell);
    let (_, from, to) = crate::tracker::day_bounds(Some("1970-01-12")).unwrap();
    let folder = r.t.day_blocks(from, to).unwrap().iter().find_map(|b| b["folder"].as_str().filter(|f| !f.is_empty()).map(str::to_string)).expect("a block with a folder");
    let dir = tempfile::tempdir().unwrap();
    let rules = Arc::new(ContentRules::default());
    rules.set_gate(Arc::new(Ruled(folder.clone())));
    let ruled = folder.clone();
    rules.set_ruled(Arc::new(move || Ok(vec![ruled.clone()])));
    let ask = |input: serde_json::Value, rules: Option<Arc<ContentRules>>| {
        let (tool, ctx) = (&tool, ctx(dir.path(), rules));
        async move { tool.call(input, ctx).await.unwrap().content }
    };
    // No rules installed: as before.
    let before = ask(json!({"action": "day", "date": "1970-01-12"}), None).await;
    assert!(before.contains("By project: kagent ") && before.contains("KA-31") && !before.contains(WITHHELD), "{before}");
    // The minutes the clock of the rig gave (29 or 30), the same in every answer.
    let work = before.lines().find(|l| l.starts_with("Work ")).unwrap().split(',').next().unwrap().to_string();
    let minutes = work.trim_start_matches("Work ").to_string();
    // A turn at a remote model: the hours stay, the name and the key do not.
    rules.set_scope("s", TurnScope { project: None, refs: vec!["remote::m".into()] });
    for input in [json!({"action": "day", "date": "1970-01-12"}), json!({"action": "week", "date": "1970-01-12"}), json!({"action": "evidence", "date": "1970-01-12"})] {
        let out = ask(input.clone(), Some(rules.clone())).await;
        for word in ["kagent", "KA-31", "CyberGrid"] {
            assert!(!out.contains(word), "{word} in the answer to {input}: {out}");
        }
        assert!(out.contains(WITHHELD), "{input}: {out}");
    }
    let day = ask(json!({"action": "day", "date": "1970-01-12"}), Some(rules.clone())).await;
    assert!(day.contains(&work) && day.contains(&format!("By project: {WITHHELD} {minutes}")) && day.contains(&format!("By ticket: {WITHHELD} {minutes}")), "{day}");
    // A turn the rule allows, and the project's own conversation, see it.
    rules.set_scope("s", TurnScope { project: None, refs: vec!["local::m".into()] });
    assert!(ask(json!({"action": "day", "date": "1970-01-12"}), Some(rules.clone())).await.contains(&format!("By project: kagent {minutes}")));
    rules.set_scope("s", TurnScope { project: Some(folder), refs: vec!["remote::m".into()] });
    assert!(ask(json!({"action": "day", "date": "1970-01-12"}), Some(rules.clone())).await.contains("KA-31"));
}
