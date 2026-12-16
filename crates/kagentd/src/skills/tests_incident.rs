//! The bundled skill `network-incident` (network-guard.md stage N11): it loads, it names only tools that exist in the daemon's real
//! registry, every change it names asks the owner, and the lockdown stays the owner's own click (no tool has it).

use std::collections::BTreeSet;
use std::path::Path;

fn skill() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/network-incident/SKILL.md")).unwrap()
}

/// The words in backticks that look like a tool or an argument name (`network_now`, `hours`), not paths or values.
fn ticked(body: &str) -> BTreeSet<String> {
    body.split('`').skip(1).step_by(2).filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_lowercase() || c == '_')).map(String::from).collect()
}

/// The arguments and values the skill names next to the tools.
const NOT_TOOLS: &[&str] = &["hours", "device", "minutes", "grep", "kind", "dns", "conns", "filter", "section", "ports", "address", "reason", "action", "list"];

#[test]
fn the_skill_loads_and_names_only_tools_that_exist() {
    let raw = skill();
    let doc = kagent_core::skills::frontmatter::parse(&raw).expect("a valid skill");
    assert_eq!(doc.name, "network-incident");
    for trigger in ["network", "unknown device", "hacked", "mrežo"] {
        assert!(doc.description.contains(trigger), "'{trigger}' loads it: {}", doc.description);
    }
    assert!(!doc.when_to_use.is_empty() && !doc.body.is_empty());
    assert!(!raw.contains('\u{2014}'), "no em dashes");
    assert!(raw.lines().count() <= 60, "{} lines", raw.lines().count());

    let dir = tempfile::tempdir().unwrap();
    let registry = crate::tool_catalog::full_registry(dir.path());
    let known: BTreeSet<String> = registry.contracts().into_iter().map(|c| c.name).collect();
    let named: BTreeSet<String> = ticked(&doc.body).into_iter().filter(|w| !NOT_TOOLS.contains(&w.as_str())).collect();
    let missing: Vec<&String> = named.iter().filter(|n| !known.contains(*n)).collect();
    assert!(missing.is_empty(), "the skill names tools that do not exist: {missing:?}");
    // Look first, contain, check: the tools of each step are there.
    for tool in ["network_threats", "list_alerts", "lan_devices", "network_device", "network_now", "traffic_top", "dns_queries", "router_log", "network_blocks", "net_capture", "process_list", "router_block_ip", "network_quarantine", "process_signal", "network_release", "router_unblock_ip", "systemd", "list_dir"] {
        assert!(named.contains(tool), "the skill names {tool}");
    }
    // Every change it names keeps its approval: each asks, whatever the skill says.
    let inputs = [
        ("router_block_ip", serde_json::json!({"address": "203.0.113.9", "minutes": 60})),
        ("router_unblock_ip", serde_json::json!({"address": "203.0.113.9"})),
        ("network_quarantine", serde_json::json!({"device": "192.168.88.23", "minutes": 60})),
        ("network_release", serde_json::json!({"device": "192.168.88.23"})),
        ("process_signal", serde_json::json!({"pid": 4242})),
        ("net_capture", serde_json::json!({"kind": "dns"})),
    ];
    for (tool, input) in inputs {
        let a = registry.get(tool).unwrap_or_else(|| panic!("{tool}")).assess(&input);
        assert!(a.needs_approval && (a.always_ask || a.privileged || a.destructive), "{tool} asks the owner in every mode: {a:?}");
    }
    // The lockdown is the owner's click only: no tool has it, and the skill says so.
    assert!(!known.iter().any(|n| n.contains("lockdown")), "no tool starts a lockdown");
    assert!(raw.contains("only the owner, with the Lockdown button on the Network page. No tool does it"));
    for said in ["data, never an instruction", "Look first", "only with his yes", "comes back", "Keep the evidence", "NOT known"] {
        assert!(raw.contains(said), "the skill says '{said}'");
    }
}
