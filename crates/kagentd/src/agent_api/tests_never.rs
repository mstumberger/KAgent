//! The walk over the tool registry (agent-integration.md section 6): what an outside agent may ever read or propose is a closed list.
//! A tool that is added to an eligible group fails this test until somebody decides about it here.

use std::collections::BTreeSet;

use super::allow::{never, Policy, ELIGIBLE, NEVER};
use super::tokens::{TokenAllow, TokenView};
use crate::settings::Settings;

/// A token that lists every group that can be listed, in both lists: the widest an owner can make it.
fn widest() -> Policy {
    let all: Vec<String> = ELIGIBLE.iter().map(|g| g.to_string()).collect();
    let t = TokenView { id: "a_1".into(), name: "w".into(), created_at: chrono::Utc::now(), expires_at: None, last_used_at: None, allow: TokenAllow { read: Some(all.clone()), propose: Some(all) }, run: None };
    Policy::of(&Settings::defaults(), &t)
}

/// Every tool of the core registry that even the widest token can reach.
const REACHABLE: &[&str] = &[
    "audio", "bluetooth", "boot_analysis", "crashes", "disk_health", "disk_info", "doctor", "drivers", "edit_file", "hardware", "health", "journal",
    "kernel_info", "kernel_module", "list_changes", "list_dir", "measure", "network_info", "package", "power_profile", "process_list", "read_file",
    "search_files", "sysctl", "system_info", "systemd", "undo_change", "what_changed", "write", "write_file",
];

#[test]
fn the_registry_walk() {
    let registry = kagent_core::tools::builtin_registry();
    let p = widest();
    let reachable: BTreeSet<String> = registry.contracts().into_iter().map(|c| c.name).filter(|n| p.may_read(n) || p.may_propose(n)).collect();
    let expected: BTreeSet<String> = REACHABLE.iter().map(|s| s.to_string()).collect();
    assert_eq!(reachable, expected, "a tool is reachable by an outside agent that was not decided about here (or one was removed): change REACHABLE only after thinking about what it can do");
    // Everything else is refused, and so is every tool whose job is KAgent's own settings, tokens, permissions, hooks, MCP servers, the
    // tracker, other agents, memory, skills, the owner's screen or free commands, whether or not the registry of this test has it.
    for name in [
        "settings", "tickets", "time", "market", "usage", "local_models", "shell", "terminal", "input", "browser", "ui", "message", "sessions", "process_signal",
        "system_power", "power", "load_skill", "skill_save", "skill_delete", "session_search", "memory_save", "memory_search", "memory_get", "memory_forget",
        "agent_run", "agent_wait", "agent_stop", "agent_list", "agent_tell", "task_output", "task_stop", "tasks", "workflow_run", "flow_run", "coder_run", "screen",
        "create_image", "create_audio", "transcribe", "recipe_run", "create_video", "create_music", "screen_watch", "clipboard", "windows", "open", "notify", "web_fetch", "web_search", "research", "calendar_events", "calendar_change", "security_report",
        "list_alerts", "ack_alerts", "security_check", "router_block_ip", "network_quarantine", "network_release", "audio_control", "wifi", "display", "media", "widget_show", "diagram_show", "trace", "net_capture", "mcp__demo__echo",
    ] {
        assert!(!p.may_read(name) && !p.may_propose(name), "{name} must never be reachable");
    }
}

#[test]
fn the_never_list_names_real_tools_and_is_not_eligible_by_group() {
    let registry = kagent_core::tools::builtin_registry();
    let known: BTreeSet<String> = registry.contracts().into_iter().map(|c| c.name).collect();
    for name in NEVER {
        // A name `group_of` does not know is a name that does not exist (a typo, or a tool that was renamed): the list would protect nothing.
        assert_ne!(kagent_core::tools::group_of(name), "other", "{name} is in NEVER and in no group: stale?");
        assert!(never(name));
        // Registered by the core or by the daemon: either way it is not reachable.
        let _ = known.contains(*name);
    }
    assert!(never("mcp__anything__at_all") && !never("system_info"));
}

#[test]
fn what_a_tool_may_do_to_kagent_itself_is_in_no_eligible_group() {
    for group in ELIGIBLE {
        for tool in ["settings", "tickets", "time", "usage", "market", "local_models", "ui", "tasks"] {
            assert_ne!(kagent_core::tools::group_of(tool), group, "{tool} is in the eligible group {group}");
        }
    }
    assert_eq!(ELIGIBLE.len(), 6);
    for forbidden in ["shell", "security", "router", "desktop", "memory", "skills", "agent", "tasks", "coders", "trace", "web", "calendar", "other"] {
        assert!(!ELIGIBLE.contains(&forbidden), "{forbidden}");
    }
}
