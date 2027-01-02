//! The tools a `tool` node may call (flows.md section 3.5, security work). A tool is allowed by its name or its group and everything else is
//! refused with a reason: when a definition is saved, and again by the walker right before the call.

use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::agent::hooks::protect;
use crate::tool::ToolRegistry;
use crate::tools::{group_of, is_mcp};
use crate::util::validate_schema;

/// The arguments of one node, as JSON.
pub const MAX_ARGS_BYTES: usize = 8 * 1024;

const WORK: &str = "it starts or steers other work, which the flow's budget and limits would not see";
const TURN: &str = "it belongs to the turn of a conversation";
const SECRETS: &str = "it handles the owner's secrets";
const COPIED: &str = "it reads or replaces what the owner copied, which can be a password";
const PAYS: &str = "it pays for a model that the flow's budget does not count";
const UNDECIDED: &str = "no one has decided yet whether a flow may";

/// Why a flow never calls `tool`, whatever its arguments; `None`: it may, and the permission engine decides.
pub fn denied(tool: &str) -> Option<&'static str> {
    if is_mcp(tool) {
        return Some("it is not built in, and its meaning can change under the same name");
    }
    let named = match tool {
        "tasks" | "task_output" | "task_stop" | "research" | "security_check" | "report_progress" | "ask" | "screen_watch" | "flow_run" => Some(WORK),
        "tickets" => Some("a ready ticket starts work by itself"),
        "settings" | "local_models" | "guard_pause" => Some("it changes KAgent's own settings or switches a guard of it off"),
        "ack_alerts" => Some("it silences KAgent's own alerts"),
        "message" => Some("it types to another person in the owner's name, and the words are the owner's to say"),
        "undo_change" => Some("it can put back an older state of KAgent's own files"),
        "shell" | "terminal" | "input" => Some("it runs any command: a check node runs one that the owner approved by its words"),
        "browser" => Some("it acts in the owner's own browser, signed in as them"),
        "secret_request" | "secret_run" => Some(SECRETS),
        "clipboard" => Some(COPIED),
        "goal_end" | "ask_owner" | "tool_search" | "sessions" | "ui" | "widget_show" | "diagram_show" | "focus_context" => Some(TURN),
        "time" | "usage" => Some("whether it may be read depends on the model that reads, and this call has none"),
        "screen" => Some(PAYS),
        _ if ["workflow_", "agent_", "coder_"].iter().any(|p| tool.starts_with(p)) => Some(WORK),
        _ if ["todo_", "plan_"].iter().any(|p| tool.starts_with(p)) => Some(TURN),
        _ => None,
    };
    named.or_else(|| match group_of(tool) {
        "memory" => Some("it writes KAgent's memory, or reads what a project's rule keeps to the turns of some models"),
        "skills" => Some("it changes the skills, or loads one: a skill node names one"),
        "media" => Some(PAYS),
        "system" | "kernel" | "services" | "files" | "hardware" | "web" | "calendar" | "home" | "kube" | "change" | "security" | "router" | "network" | "trace" => None,
        // Two groups that hold some of everything: the ones that were looked at, by name.
        "agent" if tool == "market" => None,
        "desktop" if matches!(tool, "audio_control" | "bluetooth_control" | "wifi" | "display" | "windows" | "notify" | "open" | "media" | "open_in_editor" | "projects" | "system_power") => None,
        _ => Some(UNDECIDED),
    })
}

/// What is wrong with the arguments whatever the tool is: the rule that no text of a node gets into them, their size and what a file can hold.
pub(super) fn args_problem(args: &Map<String, Value>) -> Option<String> {
    let all = Value::Object(args.clone());
    // Said first: it is the mistake to explain.
    if all.to_string().contains("{{") || holds_reference(&all) {
        return Some("the arguments of a tool never hold `{{`: text of another node is not put into them".into());
    }
    if all.to_string().len() > MAX_ARGS_BYTES {
        return Some(format!("`args` is at most {} KB", MAX_ARGS_BYTES / 1024));
    }
    odd(&all).map(|what| format!("`args`: {what}"))
}

fn holds_reference(v: &Value) -> bool {
    match v {
        Value::String(s) => s.contains("{{"),
        Value::Array(items) => items.iter().any(holds_reference),
        Value::Object(map) => map.iter().any(|(k, v)| k.contains("{{") || holds_reference(v)),
        _ => false,
    }
}

/// What the file format cannot hold, so that it is refused and never read back as something else.
fn odd(v: &Value) -> Option<String> {
    match v {
        Value::Null => Some("a value is a text, a whole number, true or false, a list or an object".into()),
        Value::Number(n) if n.as_i64().is_none() => Some("a number is a whole one".into()),
        Value::Array(items) => items.iter().find_map(odd),
        Value::Object(map) => map.iter().find_map(|(k, v)| {
            let plain = !k.is_empty() && k.len() <= 64 && k.starts_with(|c: char| c.is_ascii_alphabetic()) && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if plain { odd(v) } else { Some("a name is letters, digits, `_` and `-`, at most 64, starting with a letter".into()) }
        }),
        _ => None,
    }
}

/// What is wrong with a call of `tool` with `args` by a flow in `project` (`None`: it is being saved), as the end of a sentence.
pub(super) fn problem(registry: &ToolRegistry, tool: &str, args: &Map<String, Value>, project: Option<&str>) -> Option<String> {
    let shown = super::check::shown(tool);
    // A tool that is refused is refused by its own reason, also where it is not installed.
    let named = is_mcp(tool) || group_of(tool) != "other";
    if let Some(why) = denied(tool).filter(|_| named) {
        return Some(format!("a flow does not call `{shown}`: {why}"));
    }
    let Some(found) = registry.get(tool) else { return Some(format!("there is no tool `{shown}`")) };
    if let Some(why) = denied(tool) {
        return Some(format!("a flow does not call `{shown}`: {why}"));
    }
    if let Some(why) = args_problem(args) {
        return Some(why);
    }
    let schema = &found.contract().input_schema;
    if let Some(name) = args.keys().find(|k| schema.pointer("/properties").is_none_or(|p| p.get(k.as_str()).is_none())) {
        return Some(format!("`args`: `{shown}` has no argument `{}`", super::check::shown(name)));
    }
    if let Some(issue) = validate_schema(schema, &Value::Object(args.clone())).into_iter().next() {
        return Some(format!("`args`: {}", super::check::shown_line(&issue)));
    }
    // A tool reads a relative path from the folder the daemon runs in, which is the home folder as a service.
    let bases: Vec<PathBuf> = [Some(protect::home()), std::env::current_dir().ok(), project.map(PathBuf::from)].into_iter().flatten().collect();
    let walks = WALKS.contains(&tool);
    let own = |p: &str| bases.iter().any(|base| if walks { protect::kagents_own_below(p, base) } else { protect::kagents_own(p, base) });
    let mut paths = args.iter().filter(|(k, _)| PATHS.contains(&k.as_str())).filter_map(|(_, v)| v.as_str()).map(|p| p.strip_prefix("file://").unwrap_or(p)).peekable();
    if walks && paths.peek().is_none() {
        return Some(format!("a flow calls `{shown}` only with a `path`: without one it reads the whole home folder, KAgent's own files too"));
    }
    paths.any(own).then(|| if walks { format!("a flow does not call `{shown}` on a file of KAgent's own or a folder above one") } else { format!("a flow does not call `{shown}` on a file of KAgent's own") })
}

/// The tools that read what is in the files below a folder (`list_dir` gives the names in one).
const WALKS: [&str; 1] = ["search_files"];

/// The arguments that name a file or a folder.
const PATHS: [&str; 7] = ["path", "file_path", "file", "target", "folder", "dir", "cwd"];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn of(tool: &str, args: Value) -> Option<String> {
        problem(&crate::tools::builtin_registry(), tool, args.as_object().unwrap(), None)
    }

    /// Every row of the table of flows.md section 3.5, by a name or by its group.
    #[test]
    fn every_row_of_the_table_is_refused() {
        for (tools, why) in [
            (vec!["workflow_run", "workflow_status", "workflow_stop", "workflow_answer", "workflow_message", "flow_run", "agent_run", "agent_wait", "agent_stop", "agent_list", "agent_tell", "coder_run", "coder_sessions", "tasks", "task_output", "task_stop", "research", "security_check", "report_progress", "ask", "screen_watch"], WORK),
            (vec!["tickets"], "a ready ticket"),
            (vec!["settings", "local_models", "guard_pause"], "KAgent's own settings"),
            (vec!["ack_alerts"], "KAgent's own alerts"),
            (vec!["message"], "in the owner's name"),
            (vec!["undo_change"], "KAgent's own files"),
            (vec!["memory_save", "memory_search", "memory_get", "memory_forget", "session_search"], "KAgent's memory"),
            (vec!["load_skill", "skill_save", "skill_delete"], "the skills"),
            (vec!["shell", "terminal", "input"], "any command"),
            (vec!["browser"], "signed in as them"),
            (vec!["secret_request", "secret_run"], SECRETS),
            (vec!["clipboard"], COPIED),
            (vec!["todo_write", "todo_read", "plan_enter", "plan_exit", "goal_end", "ask_owner", "tool_search", "sessions", "ui", "widget_show", "diagram_show", "focus_context"], TURN),
            (vec!["time", "usage"], "the model that reads"),
            (vec!["create_image", "create_audio", "create_video", "create_music", "transcribe", "recipe_run", "read_text", "screen"], PAYS),
            (vec!["mcp__demo__echo", "mcp__code-graph__search"], "not built in"),
        ] {
            for tool in tools {
                let said = of(tool, json!({})).unwrap_or_else(|| panic!("{tool} may be called"));
                assert!(said.starts_with(&format!("a flow does not call `{tool}`: ")) && said.contains(why), "{said}");
            }
        }
        assert_eq!(of("brand_new", json!({})).unwrap(), "there is no tool `brand_new`");
        assert_eq!(denied("brand_new"), Some(UNDECIDED), "a tool nobody looked at");
    }

    #[test]
    fn the_arguments_fit_the_schema_and_hold_no_text_of_a_node() {
        assert_eq!(of("read_file", json!({"path": "~/notes.txt", "max_lines": 20})), None);
        let braces = "the arguments of a tool never hold `{{`: text of another node is not put into them";
        for bad in [json!({"path": "{{nodes.a.text}}"}), json!({"path": "x", "{{input.goal}}": 1}), json!({"path": ["a", {"b": "{{"}]})] {
            assert_eq!(of("read_file", bad).unwrap(), braces);
        }
        for (args, said) in [
            (json!({}), "`args`: input.path: required"),
            (json!({"path": 7}), "`args`: input.path: expected string"),
            (json!({"path": "x", "mode": "rw"}), "`args`: `read_file` has no argument `mode`"),
            (json!({"path": "x", "max_lines": 1.5}), "`args`: a number is a whole one"),
            (json!({"path": null}), "`args`: a value is"),
            (json!({"path": "x", "a b": 1}), "`args`: a name is letters"),
            (json!({"path": "x".repeat(9_000)}), "`args` is at most 8 KB"),
        ] {
            let got = of("read_file", args).unwrap();
            assert!(got.starts_with(said), "{got}");
        }
    }

    #[test]
    fn a_file_of_kagents_own_is_no_argument() {
        let (config, data) = protect::dirs();
        for path in [config.join("settings.json"), config.join("workflows/../flows/f.yaml"), config.join("memory/x.md"), config.join("skills/mine/SKILL.md"), config.join("a/new-name.txt"), data.join("sessions/a.json"), data.clone()] {
            for tool in ["read_file", "write_file"] {
                let said = of(tool, json!({"path": path.to_string_lossy(), "content": "x"}).as_object().map(|o| Value::Object(o.iter().filter(|(k, _)| tool == "write_file" || *k != "content").map(|(k, v)| (k.clone(), v.clone())).collect())).unwrap());
                assert_eq!(said.unwrap(), format!("a flow does not call `{tool}` on a file of KAgent's own"), "{}", path.display());
            }
        }
        // A relative path is read from the project, and a link leads where it leads.
        let dir = tempfile::tempdir().unwrap();
        let up = format!("{}{}", "../".repeat(20), config.join("settings.json").to_string_lossy().trim_start_matches('/'));
        let args = json!({"path": up});
        assert!(problem(&crate::tools::builtin_registry(), "read_file", args.as_object().unwrap(), Some(&dir.path().to_string_lossy())).is_some());
        assert_eq!(of("list_dir", json!({"path": "~"})), None);
    }

    #[test]
    fn a_search_never_covers_a_file_of_kagents_own() {
        let (config, data) = protect::dirs();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::os::unix::fs::symlink("/", &root).unwrap();
        let of = |args: Value| problem(&crate::tools::builtin_registry(), "search_files", args.as_object().unwrap(), Some(&dir.path().to_string_lossy()));
        let text = |p: &std::path::Path| p.to_string_lossy().to_string();
        for path in ["/".into(), "~".into(), "~/".into(), "~/x/..".into(), ".".into(), text(&protect::home()), text(config.parent().unwrap()), text(data.parent().unwrap()), text(&config), text(&data.join("sessions")), text(&root)] {
            assert_eq!(of(json!({"pattern": "x", "path": path})).as_deref(), Some("a flow does not call `search_files` on a file of KAgent's own or a folder above one"), "{path}");
        }
        assert!(of(json!({"pattern": "x"})).unwrap().starts_with("a flow calls `search_files` only with a `path`"));
        assert_eq!(of(json!({"pattern": "x", "path": text(dir.path())})), None);
        // As it is saved, when no project is known.
        assert!(problem(&crate::tools::builtin_registry(), "search_files", json!({"pattern": "x", "path": "~/.config"}).as_object().unwrap(), None).is_some());
    }
}
