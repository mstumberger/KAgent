//! What a flow may name in this daemon (flows.md sections 3.5 and 3.6, security work): the real registry against the list of section 3.5, and the
//! real skill library.

use std::sync::Arc;

use kagent_core::content_rule::ContentRules;
use kagent_core::skills::{SkillProjects, SkillRoot, SkillSource};
use kagent_core::workflow::flow::tool_denied;
use serde_json::{json, Value};

use crate::skills::SkillHub;

/// The tools a `tool` node may call, each looked at. A new tool lands here or in the table of section 3.5 by a decision, never by itself.
const MAY: &[&str] = &[
    "audio", "audio_control", "bluetooth", "bluetooth_control", "boot_analysis", "calendar_change", "calendar_events", "calendar_report",
    "crashes", "disk_health", "disk_info", "display", "dns_queries", "doctor", "drivers", "edit_file", "hardware", "health", "journal", "kernel_info",
    "kernel_module", "lan_devices", "list_alerts", "list_changes", "list_dir", "measure", "media", "net_capture", "network_blocks", "network_device",
    "network_info", "network_now", "network_quarantine", "network_release", "network_threats", "notify", "open", "open_in_editor", "package",
    "place_search", "power", "power_profile", "process_list", "process_signal", "projects", "read_file", "router_block_ip", "router_lists",
    "router_log", "router_status", "router_unblock_ip", "search_files", "security_report", "sysctl", "system_info", "system_power", "systemd",
    "trace", "traffic_top", "web_fetch", "web_search", "what_changed", "wifi", "windows", "write", "write_file",
];

#[test]
fn every_tool_of_the_daemon_was_decided_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut may: Vec<String> = crate::tool_catalog::full_registry(dir.path()).contracts().into_iter().map(|c| c.name).filter(|n| tool_denied(n).is_none()).collect();
    may.sort();
    assert_eq!(may, MAY);
}

/// The library `triage` (and `off`, switched off) as the daemon has it, with the record of the project of each.
fn library(home: &std::path::Path) -> (Arc<SkillHub>, Arc<SkillProjects>) {
    for name in ["triage", "off"] {
        let at = home.join("skills").join(name);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("SKILL.md"), format!("---\nname: {name}\ndescription: d\n---\nRun ${{CLAUDE_SKILL_DIR}}/a.sh")).unwrap();
    }
    let projects = Arc::new(SkillProjects::at(home.join("skill-projects.json")));
    let root = SkillRoot { path: home.join("skills"), source: SkillSource::User };
    let hub = SkillHub::new(&[root], &["off".to_string()], tokio::sync::broadcast::channel(4).0, home.join("usage.json")).with_guard(Arc::new(ContentRules::default()), projects.clone());
    (Arc::new(hub), projects)
}

#[tokio::test]
async fn a_skill_node_names_a_skill_that_is_on_and_may_be_used_in_the_project() {
    let (runs, dir) = super::tests::rig().await;
    let mut flow = super::flows_tests::flow("mine");
    flow["definition"]["nodes"][1] = json!({"id": "fix", "kind": "skill", "worker": {"kind": "subagent", "profile": "implementer"}, "skill": "triage", "prompt": "Do {{input.goal}}"});
    let said = |flow: &Value| runs.check_flow("mine", flow).unwrap();
    assert_eq!(said(&flow).as_deref(), Some("node `fix`: there is no skill `triage`"), "no library yet");
    let (hub, projects) = library(dir.path());
    runs.set_skills(hub);
    assert_eq!(said(&flow), None);
    let (skill, folder) = (runs.engine.flow_skill("triage", Some("/any/where")).unwrap(), dir.path().join("skills/triage"));
    assert_eq!(skill.body, format!("Run {}/a.sh", folder.display()), "without its frontmatter, with its folder");
    assert_eq!(skill.dir, Some(folder), "whose files count for an approval");
    flow["definition"]["nodes"][1]["skill"] = "off".into();
    assert_eq!(said(&flow).as_deref(), Some("node `fix`: there is no skill `off`"));
    projects.set("triage", Some(&dir.path().to_string_lossy())).unwrap();
    assert!(runs.engine.flow_skill("triage", Some("/any/where")).is_none(), "it carries another project");
    assert!(runs.engine.flow_skill("triage", Some(&dir.path().to_string_lossy())).is_some());
    std::fs::write(dir.path().join("skill-projects.json"), "{ damaged").unwrap();
    assert!(runs.engine.flow_skill("triage", Some(&dir.path().to_string_lossy())).is_none(), "nobody knows its project: it is not given");
}

#[tokio::test]
async fn the_check_route_knows_every_kind() {
    let (runs, _dir) = super::tests::rig().await;
    let said = |node: Value| {
        let mut flow = super::flows_tests::flow("mine");
        flow["definition"]["nodes"][1] = node;
        runs.check_flow("mine", &flow).unwrap()
    };
    let sub = |why: &str| Some(format!("node `fix`: {why}"));
    let shell = said(json!({"id": "fix", "kind": "tool", "tool": "shell", "args": {"command": "id"}}));
    assert!(shell.unwrap().starts_with("node `fix`: a flow does not call `shell`: "));
    assert_eq!(said(json!({"id": "fix", "kind": "skill", "worker": {"kind": "subagent", "profile": "implementer"}, "skill": "nope", "prompt": "x"})), sub("there is no skill `nope`"));
    assert_eq!(said(json!({"id": "fix", "kind": "for_each", "list": "nodes.sub.fields.x", "node": "gone"})), sub("there is no node `gone` to run"));
    assert_eq!(said(json!({"id": "fix", "kind": "conversation", "to": "new", "text": "x"})), sub("a new conversation needs a `title` of 1 to 120 characters on one line, without `{{`"));
    assert_eq!(said(json!({"id": "fix", "kind": "conversation", "to": "origin", "text": "{{input.goal}}"})), None);
}
