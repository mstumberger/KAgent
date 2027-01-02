//! The protection table of hooks.md section 5 (scenario S32 item 3) and of token-guard.md.

use std::collections::HashMap;

use serde_json::json;

use super::*;
use crate::permission::{AllowRule, Decision, PermissionEngine, PermissionMode, ToolOverride};
use crate::tool::{CallAssessment, Tool};
use crate::tools::{change::EditFile, change::WriteFile, shell::Shell};

/// The protected files where this process finds them.
struct Files {
    settings: String,
    config: String,
    data: String,
    /// The config folder under `~` (without the `~`), when it is there: else the environment names it.
    home_form: Option<String>,
}

fn files() -> Files {
    let (config, data) = dirs();
    Files {
        settings: config.join("settings.json").display().to_string(),
        config: config.display().to_string(),
        data: data.display().to_string(),
        home_form: config.starts_with(home()).then(|| config.strip_prefix(home()).unwrap().display().to_string()),
    }
}

#[test]
fn credential_files_in_every_written_form() {
    let f = files();
    let token = format!("{}/token", f.config);
    for path in [token.clone(), format!("{}/router.secret", f.config), format!("{}/telegram.secret", f.config), format!("{}/search.secret", f.config), format!("{}/calendar.json", f.config), format!("{}/maps.secret", f.config), format!("{}/jira.secret", f.config), format!("{}/../kagent/token", f.config), format!("{}/./token", f.config)] {
        assert!(is_credential(&path), "{path}");
    }
    for path in [f.settings.clone(), format!("{}/token.bak", f.config), format!("{}/skills/token/SKILL.md", f.config), "/tmp/token".to_string(), format!("{}/sessions/token.jsonl", f.data), f.config.clone()] {
        assert!(!is_credential(&path), "{path}");
    }
    if let Some(home_form) = &f.home_form {
        assert!(is_credential(&format!("~/{home_form}/token")));
        assert!(is_credential(&format!("$HOME/{home_form}/token")));
    }
}

#[test]
fn the_tracker_database_is_a_credential_file() {
    let f = files();
    for name in ["tracker.sqlite", "tracker.sqlite-wal", "tracker.sqlite-shm"] {
        assert!(is_credential(&format!("{}/{name}", f.data)), "{name}");
    }
    assert!(!is_credential(&format!("{}/usage.sqlite", f.data)), "the other counters are not the tracker");
}

fn reads_credential(command: &str) -> bool {
    boundary::credential_refusal(command, None).is_some()
}

/// The sentence of a card about one of KAgent's own files, which must name it.
fn names_the_file(d: Decision, name: &str) -> bool {
    matches!(d, Decision::Ask { reason } if reason.starts_with("changes KAgent's own files (") && reason.contains(name))
}

#[test]
fn the_file_tools_see_a_protected_file_in_every_written_form() {
    let f = files();
    let agents = format!("{}/agents", f.config);
    for path in [f.settings.clone(), format!("{}/telegram.json", f.config), format!("{}/telegram-strangers.json", f.config), format!("{}/audit.jsonl", f.data), format!("{}/audit.20261204T070000123Z.jsonl", f.data), format!("{}/tasks.json", f.data), agents.clone(), format!("{agents}/general.md"), format!("{}/workflows", f.config), format!("{}/workflows/mine.yaml", f.config), format!("{}/flows", f.config), format!("{}/flows/mine.yaml", f.config), format!("{}/flows/layouts/mine.json", f.config), format!("{}/workflows/../flows/new.yaml", f.config), format!("{}/workflows/../workflows/new.yaml", f.config)] {
        assert!(is_protected(&path), "{path}");
    }
    // The conversations (routes.md section 12.12.4): a write tool could take the project off one, and its rule with it.
    for path in [format!("{}/sessions", f.data), format!("{}/sessions/x.jsonl", f.data), format!("{}/sessions/x.meta.json", f.data), format!("{}/sessions/x/images/a.png", f.data)] {
        assert!(is_protected(&path), "{path}");
    }
    assert!(is_protected(&format!("{}/agents/../settings.json", f.config)), "`..` is resolved");
    assert!(is_protected(&format!("{}/./settings.json", f.config)));
    for path in [format!("{}/settings.json.bak", f.config), format!("{}/skills/x/SKILL.md", f.config), format!("{}/alerts.json", f.data), format!("{}/audit.notes.jsonl", f.data)] {
        assert!(!is_protected(&path), "{path}");
    }
    assert!(!is_protected("/tmp/settings.json"), "another program's settings file");
    if let Some(suffix) = &f.home_form {
        assert!(is_protected(&format!("~/{suffix}/settings.json")), "`~` names the home folder");
        assert!(is_protected(&format!("~/{suffix}/agents/new.md")));
    }
    assert!(!is_protected("~/kagent-s32-other.txt"));
    // A folder linked to the config folder is the config folder: the tool follows it when it writes.
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(&f.config, dir.path().join("link")).unwrap();
    assert!(is_protected(dir.path().join("link").join("settings.json").to_str().unwrap()));
}

#[test]
fn the_shell_sees_a_redirect_or_an_in_place_edit_of_a_protected_file() {
    let f = files();
    let (settings, config, agents) = (&f.settings, &f.config, &format!("{}/agents", f.config));
    let changes = [
        format!("echo {{}} > {settings}"),
        format!("echo x >> {settings}"),
        format!("cat a | tee {settings}"),
        format!("echo x | sudo tee {settings}"),
        format!("sed -i s/a/b/ {settings}"),
        format!("sed -i.bak 's/a/b/' {settings}"),
        format!("rm {settings}"),
        format!("rm -rf -- {config}"),
        format!("rm {config}/settings*"),
        format!("mv /tmp/new.json {settings}"),
        format!("mv {settings} /tmp/gone.json"),
        format!("cp /tmp/new.json {settings}"),
        format!("cp -t {agents} /tmp/new.md"),
        format!("ln -s {settings} /tmp/door"),
        format!("echo x > {agents}/general.md"),
        format!("echo 'name: x' > {config}/workflows/x.yaml"),
        format!("cp /tmp/x.yaml {config}/workflows/x.yaml"),
        format!("cd {config}/workflows && tee mine.yaml"),
        format!("rm {config}/workflows/mine.yaml"),
        format!("echo 'name: x' > {config}/flows/x.yaml"),
        format!("cp /tmp/x.yaml {config}/flows/x.yaml"),
        format!("cd {config}/flows && tee mine.yaml"),
        format!("rm {config}/flows/mine.yaml"),
        format!("echo x 2>&1 > {settings}"),
        format!("cd {config} && echo x > settings.json"),
        format!("cd {config}; rm telegram.json"),
        format!("(cd {config}; echo x > settings.json)"),
        format!("FOO=1 rm {settings}"),
        format!("sh -c 'echo x > {settings}'"),
        format!("echo x > \"{settings}\""),
    ];
    for command in &changes {
        assert!(protected_command(command, None), "must ask: {command}");
        let a = Shell::new().assess(&json!({ "command": command }));
        assert!(a.destructive && !a.read_only && a.needs_approval, "the gate that asks in every mode: {command}");
    }
    let reads = [
        format!("cat {settings}"),
        format!("grep x {settings} | head -3"),
        format!("cp {settings} /tmp/backup.json"),
        format!("diff {settings} /tmp/new.json"),
        "echo x > other.json".to_string(),
        format!("ls {config}"),
        format!("echo \"a > b\" {settings}"),
        format!("sed s/a/b/ {settings}"),
        "cd /tmp && echo x > settings.json".to_string(),
        format!("echo x > {settings}.bak"),
        format!("echo x 2> {settings}.err"),
    ];
    for command in &reads {
        assert!(!protected_command(command, None), "need not ask: {command}");
        // (A redirect to an absolute path is "destructive" for a reason of its own, `safety.rs`.)
        assert!(!Shell::new().assess(&json!({ "command": command })).destructive || crate::safety::looks_destructive(command), "{command}");
    }
    // Through a variable of the line, in braces and by the owner's own name.
    for command in [format!("F={settings}; cp /tmp/new.json $F"), format!("D={config}; rm \"$D/settings.json\""), format!("cp /tmp/x {config}/{{settings,other}}.json")] {
        assert!(protected_command(&command, None), "must ask: {command}");
    }
    // A relative name is judged from the folder the call starts in, and from the one a `cd` names.
    assert!(!protected_command("echo x > settings.json", Some("/tmp")));
    assert!(protected_command("echo x > settings.json", Some(&f.config)));
    assert!(!protected_command("cat x", Some("~")));
    if let Some(suffix) = &f.home_form {
        let tail = suffix.strip_prefix('/').unwrap_or(suffix);
        for written in [format!("$HOME/{tail}/settings.json"), format!("${{HOME}}/{tail}/telegram.json"), format!("~/{tail}/settings.json"), format!("~{}/{tail}/settings.json", home().file_name().unwrap().to_string_lossy())] {
            assert!(protected_command(&format!("echo x > {written}"), None), "{written}");
            assert!(protected_command(&format!("cp /tmp/x {written}"), None), "cp {written}");
        }
        assert!(protected_command("echo x > settings.json", Some(&format!("~/{tail}"))), "the folder of the call, written with ~");
        assert!(protected_command("cd ~ && echo x > .config/kagent/settings.json", None), "a `cd` with ~");
    }
}

#[test]
fn the_protection_asks_in_every_mode_even_over_a_rule_and_an_override() {
    let f = files();
    let write = WriteFile::new().assess(&json!({ "path": f.settings, "content": "{}" }));
    let edit = EditFile::new().assess(&json!({ "path": f.settings, "old": "a", "new": "b" }));
    let shell = Shell::new().assess(&json!({ "command": format!("echo {{}} > {}", f.settings) }));
    let sed = Shell::new().assess(&json!({ "command": format!("sed -i s/a/b/ {}", f.settings) }));
    let reads = Shell::new().assess(&json!({ "command": format!("cat {}", f.settings) }));
    assert!(reads.read_only, "reading the file stays read-only");
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let engine = PermissionEngine::new(mode, ["write_file", "edit_file", "shell"].map(|tool| AllowRule { tool: tool.into(), prefix: String::new() }).to_vec());
        engine.set_overrides(HashMap::from([("write_file", ToolOverride::Allow), ("edit_file", ToolOverride::Allow), ("shell", ToolOverride::Allow)].map(|(t, o)| (t.to_string(), o))));
        for (tool, call) in [("write_file", &write), ("edit_file", &edit), ("shell", &shell), ("shell", &sed)] {
            assert!(names_the_file(engine.evaluate("s", tool, call), "settings.json"), "{mode:?} {tool}: {:?}", engine.evaluate("s", tool, call));
        }
        assert!(matches!(engine.evaluate("s", "shell", &reads), Decision::Allow { .. }), "{mode:?}: reading needs no card");
        let other: CallAssessment = WriteFile::new().assess(&json!({ "path": "~/kagent-s32-other.txt", "content": "x" }));
        assert!(matches!(engine.evaluate("s", "write_file", &other), Decision::Allow { .. }), "{mode:?}: any other file follows the rules");
    }
}

/// mcp-client.md section 1: a server is a command, so the agent may not write the file that holds it, nor read the one that
/// holds the values of its variables.
#[test]
fn the_files_of_the_mcp_servers_are_protected_and_their_values_are_a_credential() {
    let f = files();
    assert!(is_protected(&format!("{}/mcp.json", f.config)), "a write to mcp.json asks");
    assert!(protected_command(&format!("echo '{{}}' > {}/mcp.json", f.config), None));
    assert!(is_credential(&format!("{}/mcp.secret", f.config)), "the values are a credential file");
    assert!(reads_credential(&format!("cat {}/mcp.secret", f.config)));
    assert!(is_credential(&format!("{}/mcp-oauth.secret", f.config)), "the sign-in tokens of MCP servers are a credential file");
    assert!(reads_credential(&format!("cat {}/mcp-oauth.secret", f.config)));
    assert!(!is_credential(&format!("{}/mcp.json", f.config)), "the list of servers is readable: it holds no value");
}

/// workflows.md section 16.3: the owner's approvals of check commands decide what the engine runs unattended; the agent may not write
/// them without a card, in any written form. They hold no value, so they stay readable.
#[test]
fn the_approvals_of_check_commands_are_protected() {
    let f = files();
    let path = format!("{}/check-approvals.json", f.config);
    for p in [path.clone(), format!("{}/../kagent/check-approvals.json", f.config), format!("{}/./check-approvals.json", f.config)] {
        assert!(is_protected(&p), "{p}");
    }
    for cmd in [format!("echo '{{}}' > {path}"), format!("cp /tmp/x.json {path}"), format!("cd {} && tee check-approvals.json", f.config), format!("rm {path}"), format!("sed -i s/a/b/ {path}")] {
        assert!(protected_command(&cmd, None), "{cmd}");
    }
    assert!(!is_credential(&path));
    assert!(!is_protected("/tmp/project/.kagent/check-approvals.json"), "a file of that name in a project is nothing: it is never read");
}

/// workflows.md section 18.4: the scorecard is the engine's and the owner's record; the agent may not write or empty it without a card.
#[test]
fn the_scorecard_file_is_protected_in_every_written_form() {
    let f = files();
    let path = format!("{}/scorecard.jsonl", f.data);
    for p in [path.clone(), format!("{}/../kagent/scorecard.jsonl", f.data), format!("{}/./scorecard.jsonl", f.data)] {
        assert!(is_protected(&p), "{p}");
    }
    for cmd in [format!("echo '{{}}' > {path}"), format!("rm {path}"), format!("truncate -s 0 {path}"), format!("cd {} && tee scorecard.jsonl", f.data)] {
        assert!(protected_command(&cmd, None), "{cmd}");
    }
    assert!(!is_protected("/tmp/project/scorecard.jsonl"), "a file of that name elsewhere is nothing");
}

/// factory.md section 12.4: the desk's queue, counts and limit decide what starts unattended, and a ticket's file holds who wrote its text.
#[test]
fn the_desks_and_the_tickets_files_are_protected() {
    let f = files();
    for name in ["desk", "desk/queue.json", "desk/queue.seen", "desk/count.json", "desk/limit.json", "desk/KA-1.json", "desk/KA-1/plan-1.md", "tickets", "tickets/inbox.json"] {
        let path = format!("{}/{name}", f.data);
        assert!(is_protected(&path), "{path}");
        for cmd in [format!("rm -r {path}"), format!("cp -r /tmp/x {path}"), format!("mv {path} /tmp/x")] {
            assert!(protected_command(&cmd, None), "{cmd}");
        }
    }
    for cmd in [format!("cd {}/desk && rm queue.json", f.data), format!("echo '{{}}' > {}/desk/count.json", f.data), format!("sed -i /outsideText/d {}/tickets/kagent.json", f.data)] {
        assert!(protected_command(&cmd, None), "{cmd}");
    }
    assert!(!is_protected("/tmp/project/desk/queue.json") && !is_protected(&format!("{}/desk.md", f.data)));
}

/// triggers.md section 2: a trigger starts a workflow unattended, and a receipt is what keeps one event to one run. The same for a
/// mailbox watch (mail-watch.md section 11): its file says who is read, its folder what was read and that a Check passed.
#[test]
fn the_triggers_and_their_receipts_are_protected() {
    let f = files();
    let paths = [format!("{}/triggers.json", f.config), format!("{}/triggers", f.data), format!("{}/triggers/receipts/trg_1/ab.json", f.data), format!("{}/triggers/state/trg_1.json", f.data), format!("{}/triggers/decisions/trg_1.jsonl", f.data), format!("{}/mail-watch.json", f.config), format!("{}/mail-watch", f.data), format!("{}/mail-watch/receipts/mw_0000abcd/ab.json", f.data), format!("{}/mail-watch/checks/mw_0000abcd.json", f.data)];
    for path in paths {
        assert!(is_protected(&path), "{path}");
        for cmd in [format!("rm -r {path}"), format!("cp -r /tmp/x {path}"), format!("echo x > {path}")] {
            assert!(protected_command(&cmd, None), "{cmd}");
        }
    }
    assert!(!is_protected("/tmp/project/triggers.json"));
}

/// network-guard.md section 8: the registry of the router blocks. Deleting its rows would reset the caps; a forged row would make the
/// agent's unblock delete an entry of the owner's.
#[test]
fn the_network_guard_store_is_protected() {
    let f = files();
    for name in ["net.sqlite", "net.sqlite-wal", "net.sqlite-shm"] {
        let path = format!("{}/{name}", f.data);
        assert!(is_protected(&path), "{path}");
        for cmd in [format!("rm {path}"), format!("truncate -s 0 {path}"), format!("echo x > {path}"), format!("cp /tmp/x {path}")] {
            assert!(protected_command(&cmd, None), "{cmd}");
        }
    }
    let db = format!("{}/net.sqlite", f.data);
    assert!(protected_command(&format!("sqlite3 {db} 'DELETE FROM guard_blocks'"), None));
    assert!(protected_command(&format!("cd {} && sqlite3 net.sqlite 'INSERT INTO guard_blocks VALUES(1)'", f.data), None));
    assert!(!is_protected("/tmp/project/net.sqlite"), "a file of that name elsewhere is nothing");
}

#[test]
fn the_prices_and_the_spend_ledger_are_protected() {
    // Security (spend.md section 8): a price lowered or a ledger emptied by the agent would let a request past the spend guard.
    let f = files();
    let providers = format!("{}/providers.json", f.config);
    assert!(is_protected(&providers));
    assert!(protected_command(&format!("sed -i 's/8.00/0.00/' {providers}"), None));
    for name in ["usage.sqlite", "usage.sqlite-wal", "usage.sqlite-shm"] {
        let path = format!("{}/{name}", f.data);
        assert!(is_protected(&path), "{path}");
        assert!(protected_command(&format!("rm {path}"), None));
    }
    assert!(protected_command(&format!("sqlite3 {}/usage.sqlite 'DELETE FROM model_spend'", f.data), None));
}

#[test]
fn the_owners_coder_profiles_are_protected_and_codex_login_file_is_a_credential() {
    let f = files();
    for name in ["mine.json", "sub/x.json"] {
        assert!(is_protected(&format!("{}/coders/{name}", f.config)), "{name}");
    }
    assert!(protected_command(&format!("echo '{{}}' > {}/coders/mine.json", f.config), None), "a shell redirect into a profile");
    assert!(!is_protected(&format!("{}/codersx/mine.json", f.config)));
    let auth = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".codex")).join("auth.json");
    assert!(is_credential(&auth.display().to_string()), "Codex's login file is never read by the agent");
    assert!(!is_credential(&auth.with_file_name("config.toml").display().to_string()));
}

#[test]
fn the_projects_registry_is_protected_and_unreadable_for_the_agent() {
    // Security (sidebar.md section 12): a project the agent adds or removes would change what the owner sees and what a coder is given.
    let f = files();
    let file = format!("{}/projects.json", f.config);
    assert!(is_protected(&file), "the file tools refuse to write it");
    assert!(is_credential(&file), "and to read it");
    for cmd in [format!("echo '{{}}' > {file}"), format!("rm {file}"), format!("sed -i 's/a/b/' {file}"), format!("cp /tmp/x {file}")] {
        assert!(protected_command(&cmd, None), "{cmd}");
    }
    for cmd in [format!("cat {file}"), format!("grep path {file}")] {
        assert!(reads_credential(&cmd), "{cmd}");
    }
    assert!(!is_protected("/tmp/project/projects.json"), "a file of that name elsewhere is nothing");
    assert!(!is_credential(&format!("{}/projects.json.bak", f.config)));
}

/// workflows.md section 28.5: the record of a run is the daemon's; a worker or a conversation that could change `run.json` could change what
/// a re-run starts. The run's worktree is in the project, so everything a worker writes stays writable. The key that signs the records is a
/// credential.
#[test]
fn the_records_of_the_runs_are_protected_and_their_key_is_a_credential() {
    let f = files();
    for name in ["run_ab12cd34/run.json", "run_ab12cd34/plan.md", "run_ab12cd34/messages/m1.txt", "run_new/run.json", "./run_ab12cd34/../run_ab12cd34/run.json"] {
        let path = format!("{}/runs/{name}", f.data);
        assert!(is_protected(&path), "{path}");
        for cmd in [format!("echo '{{}}' > {path}"), format!("sed -i s/a/b/ {path}"), format!("rm {path}"), format!("cp /tmp/x {path}"), format!("mv /tmp/x {path}"), format!("tee {path}")] {
            assert!(protected_command(&cmd, None), "{cmd}");
        }
    }
    let dir = format!("{}/runs", f.data);
    assert!(is_protected(&dir) && protected_command(&format!("rm -rf {dir}"), None) && protected_command(&format!("cp -r /tmp/x {dir}/run_x"), None));
    assert!(protected_command(&format!("rm {dir}/*/run.json"), None), "a wildcard over the records");
    assert!(protected_command(&format!("cd {dir}/run_ab12cd34 && echo x > run.json"), None), "after a cd");
    // What is not the records: the project's own folders (the runs' worktrees live there), a folder of that name elsewhere, a sibling name.
    for ok in ["/tmp/project/.kagent/worktrees/run_ab12cd34-T1/src/main.rs", "/tmp/project/runs/run_x/run.json", &format!("{}/runs-notes.txt", f.data)] {
        assert!(!is_protected(ok), "{ok}");
        assert!(!protected_command(&format!("echo x > {ok}"), None), "{ok}");
    }
    let secret = format!("{}/runs.secret", f.config);
    assert!(is_credential(&secret), "{secret}");
    assert!(reads_credential(&format!("cat {secret}")));
    assert!(!is_credential("/tmp/project/runs.secret"));
}

/// install.md section 2: the release the service runs from is the owner's; a model that could write there could change the program that
/// starts at the next login.
#[test]
fn the_installed_releases_are_protected_like_the_records_of_the_runs() {
    let root = home().join(".local/lib/kagent");
    for path in ["releases/abc123abc123/bin/kagentd", "releases/abc123abc123/web/dist/index.html", "state", "unit.original", ".kagent-install"] {
        let p = root.join(path).display().to_string();
        assert!(is_protected(&p), "{p}");
        for cmd in [format!("echo x > {p}"), format!("rm {p}"), format!("cp /tmp/x {p}"), format!("mv /tmp/x {p}")] {
            assert!(protected_command(&cmd, None), "{cmd}");
        }
    }
    assert!(protected_command(&format!("rm -rf {}", root.display()), None));
    assert!(!is_protected(&home().join(".local/lib/kagent-notes/x").display().to_string()), "a sibling name");
}

/// memory.md section 11.1: a model with the file tools could lift the hold of an imported file by changing `reviewed` or `source` in it; the
/// memory folder asks in every mode. Reads are not changed (the shell's `cat` stays read-only); the memory tools write through the daemon.
#[test]
fn the_memory_folder_is_protected_for_writes_and_reads_stay_as_they_are() {
    let f = files();
    for name in ["x.md", "reference/x.md", "projects/acme/y.md", "MEMORY.md", "../memory/x.md", "./reference/../x.md"] {
        let path = format!("{}/memory/{name}", f.config);
        assert!(is_protected(&path), "{path}");
        for cmd in [format!("echo x > {path}"), format!("echo x >> {path}"), format!("sed -i s/false/true/ {path}"), format!("tee {path}"), format!("rm {path}"), format!("mv /tmp/x {path}")] {
            assert!(protected_command(&cmd, None), "{cmd}");
        }
        assert!(!protected_command(&format!("cat {path}"), None), "a read is not a change: {path}");
        assert!(!is_credential(&path), "and the folder is no credential: {path}");
    }
    let dir = format!("{}/memory", f.config);
    assert!(is_protected(&dir) && protected_command(&format!("rm -rf {dir}"), None));
    for ok in [format!("{}/memory-notes/x.md", f.config), format!("{}/memoryx.md", f.config), "/tmp/project/memory/x.md".to_string()] {
        assert!(!is_protected(&ok), "{ok}");
    }
    let path = format!("{}/memory/reference/x.md", f.config);
    let write = WriteFile::new().assess(&json!({ "path": path, "content": "---\nreviewed: true\n---\n" }));
    let edit = EditFile::new().assess(&json!({ "path": path, "old": "reviewed: false", "new": "reviewed: true" }));
    let redirect = Shell::new().assess(&json!({ "command": format!("echo x > {path}") }));
    let read = Shell::new().assess(&json!({ "command": format!("cat {path}") }));
    assert!(read.read_only);
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let engine = PermissionEngine::new(mode, ["write_file", "edit_file", "shell"].map(|tool| AllowRule { tool: tool.into(), prefix: String::new() }).to_vec());
        for (tool, call) in [("write_file", &write), ("edit_file", &edit), ("shell", &redirect)] {
            assert!(names_the_file(engine.evaluate("s", tool, call), "memory/reference/x.md"), "{mode:?} {tool}: {:?}", engine.evaluate("s", tool, call));
        }
        assert!(matches!(engine.evaluate("s", "shell", &read), Decision::Allow { .. }), "{mode:?}: reading needs no card");
    }
}
