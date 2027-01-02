//! What a token may do (agent-integration.md section 6): the groups of `agents.allow` and the two limits that are in code, not in a
//! setting: the groups that can ever be listed, and the tools that are never available to an outside agent.

use std::path::{Component, Path, PathBuf};

use serde_json::{json, Value};

use super::tokens::{TokenAllow, TokenView};
use crate::settings::Settings;

/// The only groups that can be listed in `agents.allow`. Any other group is ignored in a list.
pub const ELIGIBLE: [&str; 6] = ["system", "kernel", "services", "files", "hardware", "change"];
/// Read-only calls, when nothing is set.
pub const DEFAULT_READ: [&str; 5] = ["system", "kernel", "services", "files", "hardware"];
/// Proposals, when nothing is set.
pub const DEFAULT_PROPOSE: [&str; 2] = ["services", "change"];

/// Tools an outside agent never gets, whatever any setting says: KAgent's own settings, tokens, permissions, hooks, MCP servers, tracker,
/// other agents, skills, memory, sessions, the owner's screen and desktop, and free commands.
pub const NEVER: &[&str] = &[
    "settings", "tickets", "time", "market", "local_models", "usage", "shell", "terminal", "input", "browser", "ui", "message", "sessions",
    "process_signal", "system_power", "power", "load_skill", "skill_save", "skill_delete", "session_search", "memory_save", "memory_search",
    "memory_get", "memory_forget", "agent_run", "agent_wait", "agent_stop", "agent_list", "agent_tell", "task_output", "task_stop", "tasks",
    "todo_write", "todo_read", "plan_enter", "plan_exit", "workflow_run", "flow_run", "workflow_status", "workflow_stop", "workflow_answer", "workflow_message", "report_progress",
    "ask", "coder_run", "coder_sessions", "trace", "screen", "screen_watch", "widget_show", "diagram_show", "clipboard", "windows", "open", "open_in_editor", "notify", "projects",
    "focus_context", "net_capture",
    // home-assistant.md section 1: an outside agent never reads or changes the owner's home.
    "home",
    // kubernetes.md section 1: nor the owner's clusters.
    "kube",
    // security-checks.md section 10: a check, and what one found, are the owner's.
    "security_check",
    // media.md section 9.3: a paid media job asks the owner every time, and an outside agent's run (a pre-approved proposal included)
    // is never where he answers (review 2 of media jobs, SH4).
    "create_video", "create_music",
];

/// The only tools a research run's token may call (coders.md section 14.4), each a read of this machine; a call still runs only when it
/// is a plain read for its input. No `change`, `security`, `router`, `memory` or `agent` tool, and no NEVER tool, is or can be here.
pub const RESEARCH_TOOLS: [&str; 22] = [
    "system_info", "process_list", "disk_info", "network_info", "what_changed", "doctor", "health", "kernel_info", "kernel_module", "sysctl", "systemd",
    "journal", "boot_analysis", "read_file", "list_dir", "search_files", "hardware", "audio", "bluetooth", "crashes", "drivers", "disk_health",
];

/// Whether the tool is one that an outside agent may never have.
pub fn never(tool: &str) -> bool {
    kagent_core::tools::is_mcp(tool) || NEVER.contains(&tool)
}

/// Whether the group can be listed at all.
pub fn eligible(group: &str) -> bool {
    ELIGIBLE.contains(&group)
}

fn groups(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for g in list {
        if eligible(g) && !out.contains(g) {
            out.push(g.clone());
        }
    }
    out
}

/// A token's own lists without the groups that can never be listed.
pub fn clean(allow: TokenAllow) -> TokenAllow {
    TokenAllow { read: allow.read.map(|l| groups(&l)), propose: allow.propose.map(|l| groups(&l)) }
}

fn builtin(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// The default lists the settings give: `agents.allow`, for read `settings.mcpToolGroups` when that is empty, the built-in list when
/// that is empty too.
pub fn defaults(settings: &Settings) -> Value {
    let (read, propose) = default_lists(settings);
    json!({"read": read, "propose": propose})
}

fn default_lists(settings: &Settings) -> (Vec<String>, Vec<String>) {
    let section = settings.agents_config().allow;
    let read = [groups(&section.read), groups(&settings.mcp_tool_groups)].into_iter().find(|l| !l.is_empty()).unwrap_or_else(|| builtin(&DEFAULT_READ));
    let propose = Some(groups(&section.propose)).filter(|l| !l.is_empty()).unwrap_or_else(|| builtin(&DEFAULT_PROPOSE));
    (read, propose)
}

/// What one token may do now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub read: Vec<String>,
    pub propose: Vec<String>,
    /// A research run's token: only these tools, whatever the groups say, and nothing to propose (coders.md section 14.4).
    pub only: Option<&'static [&'static str]>,
}

impl Policy {
    /// The token's own list where it has one, else the default. A run token's policy is fixed in code and reads no setting.
    pub fn of(settings: &Settings, token: &TokenView) -> Self {
        if token.run.is_some() {
            return Self::research();
        }
        let (read, propose) = default_lists(settings);
        Self { read: token.allow.read.as_deref().map(groups).unwrap_or(read), propose: token.allow.propose.as_deref().map(groups).unwrap_or(propose), only: None }
    }

    /// The policy of a research run's token.
    pub fn research() -> Self {
        Self { read: builtin(&DEFAULT_READ), propose: Vec::new(), only: Some(&RESEARCH_TOOLS) }
    }

    /// Whether this is a research run's policy.
    pub fn is_research(&self) -> bool {
        self.only.is_some()
    }

    fn lists(&self, tool: &str, list: &[String]) -> bool {
        !never(tool) && self.only.is_none_or(|only| only.contains(&tool)) && list.iter().any(|g| g == kagent_core::tools::group_of(tool))
    }

    /// Whether the tool may be called (read-only calls).
    pub fn may_read(&self, tool: &str) -> bool {
        self.lists(tool, &self.read)
    }

    /// Whether the tool may be proposed.
    pub fn may_propose(&self, tool: &str) -> bool {
        self.lists(tool, &self.propose)
    }
}

/// A path as written, with `~` and `$HOME` read and `.` and `..` taken out, without touching the disk.
pub fn lexical_path(text: &str) -> Option<PathBuf> {
    lexical(text)
}

fn lexical(text: &str) -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    let expanded = if text == "~" || text == "$HOME" || text == "${HOME}" {
        home.display().to_string()
    } else if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("$HOME/")).or_else(|| text.strip_prefix("${HOME}/")) {
        format!("{}/{rest}", home.display())
    } else {
        text.to_string()
    };
    if !expanded.starts_with('/') {
        return None;
    }
    let mut out = PathBuf::from("/");
    for c in Path::new(&expanded).components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(n) => out.push(n),
            _ => {}
        }
    }
    Some(out)
}

fn leaves<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|x| leaves(x, out)),
        Value::Object(m) => m.values().for_each(|x| leaves(x, out)),
        _ => {}
    }
}

/// Whether any text of the input names a place inside one of `folders` (KAgent's config and data folders).
pub fn touches(input: &Value, folders: &[PathBuf]) -> bool {
    let mut texts = Vec::new();
    leaves(input, &mut texts);
    texts.into_iter().filter_map(lexical).any(|p| folders.iter().any(|f| p.starts_with(f)))
}

/// KAgent's own folders, as the daemon resolves them now.
pub fn kagent_folders() -> Vec<PathBuf> {
    let p = crate::paths::Paths::resolve();
    let canon = |d: PathBuf| std::fs::canonicalize(&d).unwrap_or(d);
    vec![p.config.clone(), p.data.clone(), canon(p.config), canon(p.data)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn token(allow: TokenAllow) -> TokenView {
        TokenView { id: "a_1".into(), name: "t".into(), created_at: chrono::Utc::now(), expires_at: None, last_used_at: None, allow, run: None }
    }

    #[test]
    fn the_defaults_read_the_machine_and_propose_services_only() {
        let s = Settings::defaults();
        let p = Policy::of(&s, &token(TokenAllow::default()));
        assert!(p.may_read("system_info") && p.may_read("read_file") && p.may_read("journal") && p.may_read("kernel_info"));
        assert!(!p.may_read("list_changes"), "the change group is not read by default");
        assert!(p.may_propose("systemd") && p.may_propose("undo_change") && !p.may_propose("write_file") && !p.may_propose("system_info"));
    }

    #[test]
    fn a_list_is_replaced_by_the_settings_and_again_by_the_token_and_ineligible_groups_are_dropped() {
        let mut s = Settings::defaults();
        s.patch(json!({"agents": {"allow": {"read": ["system", "shell", "agent"], "propose": ["files", "router"]}}})).unwrap();
        let p = Policy::of(&s, &token(TokenAllow::default()));
        assert_eq!((p.read.as_slice(), p.propose.as_slice()), (&["system".to_string()][..], &["files".to_string()][..]));
        let own = Policy::of(&s, &token(TokenAllow { read: Some(vec!["hardware".into()]), propose: None }));
        assert_eq!((own.read, own.propose), (vec!["hardware".to_string()], vec!["files".to_string()]));
        let cleaned = clean(TokenAllow { read: Some(vec!["shell".into(), "system".into(), "system".into()]), propose: Some(vec!["security".into()]) });
        assert_eq!((cleaned.read, cleaned.propose), (Some(vec!["system".to_string()]), Some(vec![])));
        let mut m = Settings::defaults();
        m.mcp_tool_groups = vec!["services".into()];
        assert_eq!(Policy::of(&m, &token(TokenAllow::default())).read, ["services"], "mcpToolGroups is the default of read when agents.allow.read is empty");
    }

    #[test]
    fn a_never_tool_is_refused_even_when_its_group_is_listed() {
        let s = Settings::defaults();
        let all = token(TokenAllow { read: Some(ELIGIBLE.iter().map(|g| g.to_string()).collect()), propose: Some(ELIGIBLE.iter().map(|g| g.to_string()).collect()) });
        let p = Policy::of(&s, &all);
        for t in ["process_signal", "settings", "shell", "mcp__demo__echo", "power", "system_power", "hooks"] {
            assert!(!p.may_read(t) && !p.may_propose(t), "{t}");
        }
        assert!(p.may_propose("write_file") && p.may_propose("package"));
    }

    #[test]
    fn a_path_inside_kagents_folders_is_found_however_it_is_written() {
        let folders = vec![PathBuf::from("/home/o/.config/kagent"), PathBuf::from("/home/o/.local/share/kagent")];
        for bad in ["/home/o/.config/kagent/settings.json", "/home/o/.config/kagent/../kagent/token", "/tmp/../home/o/.local/share/kagent/audit.jsonl", "/home/o/.config/kagent"] {
            assert!(touches(&json!({"path": bad}), &folders), "{bad}");
        }
        assert!(touches(&json!({"edits": [{"file": "/home/o/.config/kagent/hooks"}]}), &folders), "nested");
        for ok in ["/home/o/.config/kagent-agent/token", "/home/o/.config/kagentx", "/tmp/a.txt", "relative/path", "plain words"] {
            assert!(!touches(&json!({"path": ok}), &folders), "{ok}");
        }
        let home = dirs::home_dir().unwrap();
        let f = vec![home.join(".config/kagent")];
        assert!(touches(&json!({"path": "~/.config/kagent/token"}), &f) && touches(&json!({"path": "$HOME/.config/kagent/token"}), &f));
    }
}
