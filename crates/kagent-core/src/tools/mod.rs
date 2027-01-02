//! Tool implementations, grouped as in `docs/specs/tools.md`.

pub mod agent_tell;
pub mod agents;
pub mod apps;
pub mod background;
pub mod change;
pub mod coder_sessions;
pub mod coders;
pub mod desktop;
pub mod discover;
pub mod display;
pub mod editor;
pub mod exec;
pub mod files;
pub mod focus;
pub mod input;
pub mod hardware;
pub mod health;
pub mod kernel;
pub mod kwin;
pub mod media;
pub mod message;
pub mod net_capture;
pub mod net_capture_read;
#[cfg(test)]
mod net_capture_tests;
pub mod power_actions;
pub mod privop;
pub mod privinfo;
pub mod privstream;
pub mod package_upgrade;
#[cfg(test)]
pub(crate) mod root_tests;
#[cfg(test)]
mod root_shell_tests;
#[cfg(test)]
mod guard_voice_tests;
#[cfg(test)]
mod package_helper_tests;
pub mod security;
pub mod seen;
pub mod services;
pub mod sessions;
pub mod sessions_edit;
pub mod shell;
pub mod shell_ask;
pub mod typed;
pub mod shell_hint;
#[cfg(test)]
mod shell_ask_tests;
pub mod tasktools;
pub mod flow;
pub mod workflow;
pub mod workflow_message;
pub mod workflow_pulls;
#[cfg(test)]
mod workflow_pulls_tests;
pub mod terminal;
pub mod terminal_x11;
pub mod named_target;
pub mod swap_view;
pub mod sys;
pub mod timeline;
pub mod trace;
pub mod undo;
pub(crate) mod undo_path;
pub mod xdg;

use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::Path;

/// Parse a tool input `Value` into a typed struct, treating `null`/missing as the
/// type's default so models that send `null` instead of `{}` still work.
pub fn parse<T: Default + DeserializeOwned>(value: Value) -> anyhow::Result<T> {
    match value {
        Value::Null => Ok(T::default()),
        v => Ok(serde_json::from_value(v)?),
    }
}

/// Read a file to a trimmed string, `None` when missing or unreadable.
pub async fn read_trim(path: impl AsRef<Path>) -> Option<String> {
    tokio::fs::read_to_string(path.as_ref()).await.ok().map(|s| s.trim().to_string())
}

/// Tool group per tool name (tools.md sections 1-12). Used by settings.toolGroups
/// to decide which tools are advertised to the model.
pub fn group_of(name: &str) -> &'static str {
    if is_mcp(name) {
        return mcp_group(name);
    }
    match name {
        "system_info" | "process_list" | "process_signal" | "disk_info" | "network_info" | "what_changed" | "doctor" | "health" => "system",
        "kernel_info" | "kernel_module" | "sysctl" => "kernel",
        "systemd" | "journal" | "boot_analysis" => "services",
        "read_file" | "list_dir" | "search_files" | "write_file" | "write" | "edit_file" => "files",
        "shell" => "shell",
        "hardware" | "power" | "power_profile" | "audio" | "bluetooth" | "crashes" | "drivers"
        | "disk_health" => "hardware",
        "load_skill" | "skill_save" | "skill_delete" => "skills",
        "tasks" => "tasks",
        // The agent's own tools (tools.md sections 19 and 21): its lists and plans, and
        // the subagents and background tasks it starts.
        "todo_write" | "todo_read" | "plan_enter" | "plan_exit" | "ask_owner" | "goal_end" | "secret_request" | "secret_run" => "agent",
        "coder_run" | "coder_sessions" => "coders",
        "agent_run" | "agent_wait" | "agent_stop" | "agent_list" | "agent_tell" | "task_output" | "task_stop" => "agent",
        // Settings by chat or voice (tools.md section 19a, voice-control.md).
        "settings" | "local_models" | "usage" | "tickets" | "tool_search" | "time" | "market" => "agent",
        // Workflow runs (tools.md section 31, workflows.md section 5).
        "flow_run" | "workflow_run" | "workflow_status" | "workflow_stop" | "workflow_answer" | "workflow_message" | "report_progress" | "ask" => "agent",
        // Memory and earlier conversations (tools.md section 18).
        "memory_save" | "memory_search" | "memory_get" | "memory_forget" | "session_search" => "memory",
        // The web tools (tools.md section 20), registered by the daemon like the memory tools.
        "web_fetch" | "web_search" | "research" => "web",
        // Models that make pictures and speech, and hear (media.md): registered by the daemon like the web tools.
        "create_image" | "create_audio" | "transcribe" | "recipe_run" | "read_text" | "create_video" | "create_music" => "media",
        // Google Calendar (tools.md section 26), registered by the daemon like the web tools.
        "calendar_events" | "calendar_change" | "place_search" | "calendar_report" => "calendar",
        // Home Assistant (home-assistant.md section 5), registered by the daemon; behind the switch `home.enabled`.
        "home" => "home",
        // Kubernetes clusters (kubernetes.md section 6), registered by the daemon; behind `kube.enabled` and a listed cluster.
        "kube" => "kube",
        // Security checks of the owner's own targets (security-checks.md section 10), registered by the daemon; behind `seccheck.enabled`.
        "security_check" => "seccheck",
        "package" | "measure" | "undo_change" | "list_changes" => "change",
        "audio_control" | "bluetooth_control" | "wifi" | "display" | "windows" | "notify" | "open" => "desktop",
        // `widget_show` and `diagram_show` (tools.md section 22) are registered by the daemon like `ui` and `sessions`.
        "media" | "open_in_editor" | "projects" | "focus_context" | "clipboard" | "input" | "browser" | "ui" | "terminal" | "system_power" | "sessions" | "screen" | "screen_watch" | "message" | "widget_show" | "diagram_show" => "desktop",
        "security_report" | "list_alerts" | "ack_alerts" => "security",
        "router_status" | "lan_devices" | "router_log" | "router_lists" | "traffic_top"
        | "router_block_ip" | "router_unblock_ip" => "router",
        // The network guard's read-only tools (network-guard.md section 11), registered by the daemon like the router tools.
        "network_now" | "network_threats" | "network_device" | "network_blocks" | "network_quarantine" | "network_release" | "guard_pause" | "dns_queries" | "net_capture" => "network",
        "trace" => "trace",
        // Unmapped tools are hidden when groups are filtered: a new tool must be added
        // here explicitly instead of silently landing in an enabled group.
        _ => "other",
    }
}

/// The prefix of the tools of MCP servers: `mcp__<server>__<tool>` (mcp-client.md section 4).
pub const MCP_PREFIX: &str = "mcp__";

/// Whether the name is a tool of an MCP server.
pub fn is_mcp(name: &str) -> bool {
    name.starts_with(MCP_PREFIX)
}

/// The group of the code graph (mcp-client.md section 10): the daemon's built-in server, one process per project.
pub const CODE_GRAPH_GROUP: &str = "mcp__code-graph";

/// Whether the name is a tool of the code graph. Unlike a server the owner added, its group is in a profile without a group list.
pub fn is_code_graph(name: &str) -> bool {
    name.strip_prefix(CODE_GRAPH_GROUP).is_some_and(|rest| rest.starts_with("__"))
}

/// The group of an MCP tool: `mcp__<server>`, one per server. The names are made once for each server and kept (a daemon has a
/// handful of servers), so the group can be a `&'static str` like every other.
fn mcp_group(name: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static GROUPS: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let group = match name[MCP_PREFIX.len()..].find("__") {
        Some(i) => &name[..MCP_PREFIX.len() + i],
        None => name,
    };
    let mut known = GROUPS.get_or_init(Default::default).lock().unwrap();
    if let Some(have) = known.get(group) {
        return have;
    }
    let leaked: &'static str = Box::leak(group.to_string().into_boxed_str());
    known.insert(leaked);
    leaked
}

/// All builtin tools. Grows with each stage.
pub fn builtin_registry() -> crate::tool::ToolRegistry {
    let mut r = crate::tool::ToolRegistry::new();
    r.register(std::sync::Arc::new(sys::SystemInfo::new()));
    r.register(std::sync::Arc::new(health::Health::new()));
    r.register(std::sync::Arc::new(sys::ProcessList::new()));
    r.register(std::sync::Arc::new(sys::ProcessSignal::new()));
    r.register(std::sync::Arc::new(sys::CommandReport::disk()));
    r.register(std::sync::Arc::new(sys::CommandReport::network()));
    r.register(std::sync::Arc::new(kernel::KernelInfo::new()));
    r.register(std::sync::Arc::new(kernel::KernelModule::new()));
    r.register(std::sync::Arc::new(kernel::Sysctl::new()));
    r.register(std::sync::Arc::new(services::Systemd::new()));
    r.register(std::sync::Arc::new(services::Journal::new()));
    r.register(std::sync::Arc::new(services::BootAnalysis::new()));
    r.register(std::sync::Arc::new(files::ReadFile::new()));
    r.register(std::sync::Arc::new(files::ListDir::new()));
    r.register(std::sync::Arc::new(files::SearchFiles::new()));
    r.register(std::sync::Arc::new(shell::Shell::new()));
    r.register(std::sync::Arc::new(hardware::Hardware::new()));
    r.register(std::sync::Arc::new(hardware::Power::new()));
    r.register(std::sync::Arc::new(hardware::Audio::new()));
    r.register(std::sync::Arc::new(hardware::Bluetooth::new()));
    r.register(std::sync::Arc::new(hardware::Crashes::new()));
    r.register(std::sync::Arc::new(hardware::Drivers::new()));
    r.register(std::sync::Arc::new(hardware::DiskHealth::new()));
    r.register(std::sync::Arc::new(change::Package::new()));
    r.register(std::sync::Arc::new(change::PowerProfile::new()));
    r.register(std::sync::Arc::new(change::WriteFile::new()));
    r.register(std::sync::Arc::new(change::Write::new()));
    r.register(std::sync::Arc::new(change::EditFile::new()));
    r.register(std::sync::Arc::new(undo::Measure::new()));
    r.register(std::sync::Arc::new(undo::UndoChange::new()));
    r.register(std::sync::Arc::new(undo::ListChanges::new()));
    r.register(std::sync::Arc::new(desktop::AudioControl::new()));
    r.register(std::sync::Arc::new(desktop::BluetoothControl::new()));
    r.register(std::sync::Arc::new(desktop::Wifi::new()));
    r.register(std::sync::Arc::new(display::Display::new()));
    r.register(std::sync::Arc::new(apps::Windows::new()));
    r.register(std::sync::Arc::new(apps::Notify::new()));
    r.register(std::sync::Arc::new(apps::Open::new()));
    r.register(std::sync::Arc::new(media::Media::new()));
    r.register(std::sync::Arc::new(editor::OpenInEditor::new()));
    r.register(std::sync::Arc::new(editor::Projects::new()));
    r.register(std::sync::Arc::new(focus::FocusContext::new()));
    r.register(std::sync::Arc::new(focus::Clipboard::new()));
    r.register(std::sync::Arc::new(focus::Input::new()));
    r.register(std::sync::Arc::new(terminal::Terminal::new()));
    r.register(std::sync::Arc::new(message::MessageTool::new()));
    r.register(std::sync::Arc::new(power_actions::SystemPower::new()));
    r.register(std::sync::Arc::new(security::SecurityReport::new()));
    r.register(std::sync::Arc::new(trace::Trace::new()));
    r.register(std::sync::Arc::new(timeline::WhatChanged::new()));
    r.register(std::sync::Arc::new(timeline::Doctor::new()));
    r
}

#[cfg(test)]
mod group_tests {
    #[test]
    fn an_mcp_tool_is_in_the_group_of_its_server() {
        assert_eq!(super::group_of("mcp__files__read"), "mcp__files");
        assert_eq!(super::group_of("mcp__files__write_all"), "mcp__files");
        assert_eq!(super::group_of("mcp__other__read"), "mcp__other");
        assert!(super::is_mcp("mcp__a__b") && !super::is_mcp("mcp_a") && !super::is_mcp("system_info"));
    }

    #[test]
    fn every_builtin_tool_has_a_group() {
        for c in super::builtin_registry().contracts() {
            assert_ne!(super::group_of(&c.name), "other", "tool {} has no group in group_of()", c.name);
        }
    }

    /// The daemon registers these with the agent's handle (`kagentd/src/main.rs`), so
    /// the loop over `builtin_registry` above does not see them.
    #[test]
    fn coder_run_has_a_group_of_its_own_that_is_kept_when_the_window_is_small() {
        assert_eq!(super::group_of("coder_run"), "coders");
        assert!(crate::context::GROUP_PRIORITY.contains(&"coders"));
    }

    #[test]
    fn the_agent_tools_belong_to_the_agent_group() {
        for name in ["goal_end", "secret_request", "secret_run", "todo_write", "todo_read", "plan_enter", "plan_exit", "ask_owner", "agent_run", "agent_wait", "agent_stop", "agent_list", "agent_tell", "task_output", "task_stop", "settings", "local_models", "usage", "tickets", "time", "market", "flow_run", "workflow_run", "workflow_status", "workflow_stop", "workflow_answer", "workflow_message", "report_progress", "ask"] {
            assert_eq!(super::group_of(name), "agent", "{name} is a tool of the agent group");
        }
        assert!(crate::context::GROUP_PRIORITY.contains(&"agent"), "and the group is among those kept when the window is small");
    }

    /// The memory tools (tools.md section 18) are registered the same way.
    #[test]
    fn the_memory_tools_belong_to_the_memory_group() {
        for name in ["memory_save", "memory_search", "memory_get", "memory_forget", "session_search"] {
            assert_eq!(super::group_of(name), "memory", "{name} is a tool of the memory group");
        }
        assert!(crate::context::GROUP_PRIORITY.contains(&"memory"), "and the group is among those kept when the window is small");
    }

    /// The web tools (tools.md section 20) are registered the same way, in the daemon.
    #[test]
    fn the_web_tools_belong_to_the_web_group() {
        for name in ["web_fetch", "web_search", "research"] {
            assert_eq!(super::group_of(name), "web", "{name} is a tool of the web group");
        }
        assert!(crate::context::GROUP_PRIORITY.contains(&"web"), "and the group is among those kept when the window is small");
    }

    /// The calendar tools (tools.md section 26) are registered the same way, in the daemon.
    #[test]
    fn the_calendar_tools_belong_to_the_calendar_group() {
        for name in ["calendar_events", "calendar_change", "place_search", "calendar_report"] {
            assert_eq!(super::group_of(name), "calendar", "{name} is a tool of the calendar group");
        }
        assert!(crate::context::GROUP_PRIORITY.contains(&"calendar"), "and the group is among those kept when the window is small");
        assert!(crate::context::hinted_groups("what is on my calendar tomorrow?").contains(&"calendar"));
        assert!(crate::context::hinted_groups("dodaj dogodek v petek").contains(&"calendar"), "also in Slovenian");
    }

    /// `widget_show` (tools.md section 22) is registered the same way.
    #[test]
    fn the_widget_tool_belongs_to_the_desktop_group() {
        assert_eq!(super::group_of("widget_show"), "desktop", "the group tools.md section 22 names");
        assert_eq!(super::group_of("diagram_show"), "desktop", "and the diagrams' (diagrams.md section 1)");
        assert!(crate::context::GROUP_PRIORITY.contains(&"desktop"), "and the group is among those kept when the window is small");
    }
}
