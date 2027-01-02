//! Every tool's decision about a project's rule (routes.md section 12.12.1): what of a conversation it can carry, and where. The agent
//! asks `door_of` for each call at execution (`agent/doors.rs`); a tool with no decision is refused in a conversation of a ruled project.

pub mod data;

use serde_json::Value;

/// What a tool can do with a conversation's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Door {
    /// Stays on this machine, or reaches only the turn's own models, which the provider layer checks.
    Inside,
    /// The tool decides with the rule itself (routes.md 12.5, 12.11, 12.12.3, 12.12.6).
    Own,
    /// Sends what the model wrote to a place the rule does not name: what, and where.
    Outside(&'static str),
    /// A picture or the text of the screen or the page: which projects it shows cannot be decided.
    Screen(&'static str),
    /// Reads files: decided by the path when it is KAgent's own data (12.12.4).
    Files,
    /// Commands as the owner, or text typed into another program: not covered (12.12.8).
    Unbounded,
}

/// The decision for tool `name` called with `input`; `None`: the tool has none yet.
pub fn door_of(name: &str, input: &Value) -> Option<Door> {
    use Door::*;
    let s = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or("");
    if crate::tools::is_code_graph(name) {
        return Some(Inside);
    }
    if crate::tools::is_mcp(name) {
        return Some(Outside("its arguments to the MCP server"));
    }
    Some(match name {
        "system_info" | "process_list" | "process_signal" | "disk_info" | "network_info" | "what_changed" | "doctor" | "health" | "kernel_info" | "kernel_module" | "sysctl"
        | "systemd" | "journal" | "boot_analysis" | "hardware" | "power" | "power_profile" | "audio" | "bluetooth" | "crashes" | "drivers" | "disk_health" | "package"
        | "measure" | "write_file" | "write" | "todo_write" | "todo_read" | "goal_end" | "secret_request" | "plan_enter" | "plan_exit" | "ask_owner" | "ask" | "report_progress" | "workflow_message"
        | "settings" | "local_models" | "usage" | "tool_search" | "market" | "notify" | "widget_show" | "diagram_show" | "audio_control" | "bluetooth_control" | "wifi" | "display"
        | "media" | "open_in_editor" | "projects" | "system_power" | "task_output" | "task_stop" | "security_report" | "list_alerts" | "ack_alerts" | "router_status" | "lan_devices"
        | "router_log" | "router_lists" | "traffic_top" | "router_block_ip" | "router_unblock_ip" | "network_now" | "network_threats" | "network_device"
        | "network_blocks" | "network_quarantine" | "network_release" | "guard_pause" | "dns_queries" | "net_capture" | "trace" => Inside,
        // The owner's own Home Assistant: entity ids and a fixed action from the table leave, never free text (home-assistant.md section 5).
        "home" => Inside,
        // The owner's own clusters: checked names and a fixed read leave, never free text (kubernetes.md section 5).
        "kube" => Inside,
        "sessions" | "session_search" | "memory_save" | "memory_search" | "memory_get" | "memory_forget" | "load_skill" | "skill_save" | "skill_delete" | "tickets"
        | "time" | "list_changes" | "undo_change" | "workflow_run" | "flow_run" | "workflow_status" | "workflow_stop" | "workflow_answer" | "agent_run" | "agent_wait" | "agent_stop"
        | "agent_list" | "agent_tell" | "coder_run" | "coder_sessions" | "create_image" | "create_audio" | "transcribe" | "recipe_run" | "create_video" | "create_music"
        // The owner's list and table only; its report asks the project rules for each repository itself (security-checks.md section 10).
        | "security_check" => Own,
        "web_search" => Outside("the search query to the search engine"),
        "web_fetch" => Outside("the address to the site"),
        "research" => Outside("the question, as search queries, to the search engines and the addresses to the sites"),
        "browser" => Outside("addresses and typed text to the pages of your browser"),
        "message" => Outside("the message to a person in a chat app"),
        "calendar_events" | "calendar_change" | "calendar_report" | "place_search" => Outside("the event's words or the query to Google"),
        // A task runs later in a session of its own, which carries no project: what it is told leaves the project.
        "tasks" if matches!(s("action"), "add" | "update") => Outside("the task's words to a scheduled turn of its own, outside this project"),
        "tasks" => Inside,
        "open" if is_address(s("target")) => Outside("the address to the site"),
        "open" => Inside,
        "read_text" if input.get("image").and_then(|i| i.get("screen")).is_some() => Screen("what is on the screen"),
        // A file is read like `read_file` (KAgent's own data by its project); an image or artifact of the conversation is its own.
        "read_text" if input.get("image").and_then(|i| i.get("file")).is_some() => Files,
        "read_text" => Inside,
        "ui" if matches!(s("action"), "snapshot" | "state" | "logs") => Screen("what KAgent's page shows"),
        "ui" => Inside,
        "screen" | "screen_watch" => Screen("what is on the screen"),
        "windows" | "focus_context" => Screen("the titles of the windows on the screen"),
        "read_file" | "list_dir" | "search_files" | "edit_file" => Files,
        "shell" | "secret_run" | "terminal" | "input" | "clipboard" => Unbounded,
        _ => return None,
    })
}

/// Whether `text` is a web address (`open` of a file stays on this machine).
fn is_address(text: &str) -> bool {
    let t = text.trim().to_ascii_lowercase();
    t.starts_with("http://") || t.starts_with("https://") || t.starts_with("www.")
}

/// The card's reason for an `Outside` or `Screen` call in a ruled conversation; `rule`: "project acme allows only local providers".
pub fn ask_reason(rule: &str, tool: &str, what: &str, screen: bool) -> String {
    if screen {
        format!("{rule}; {tool} gives this conversation {what}, which may show another project and which the rule cannot decide: allow it once?")
    } else {
        format!("{rule}; {tool} sends {what}, which the rule does not cover: allow it once?")
    }
}

/// The sentence a refused `Outside` or `Screen` call ends with: the rule, the tool and the kind of place, never the content.
pub fn refusal(rule: &str, tool: &str, what: &str, screen: bool) -> String {
    if screen {
        format!("not executed: {rule}; {tool} would give this conversation {what}, which may show another project (the owner can allow it once on its card)")
    } else {
        format!("not executed: {rule}; {tool} would send {what}, which the rule does not cover (the owner can allow it once on its card)")
    }
}

/// The sentence for a tool with no decision, in a ruled conversation.
pub fn undecided(tool: &str) -> String {
    format!("not executed: {tool} has no decision about project rules yet, so it does not run in a conversation of a project with a rule")
}

#[cfg(test)]
mod tests;
