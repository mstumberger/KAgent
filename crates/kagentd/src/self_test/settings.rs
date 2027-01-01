//! Case G9: a damaged or misspelt value of a setting that guards ends stricter, the daemon starts, and the owner is told (config.md
//! section 2.1).

use kagent_core::agent::{HookVerdict, ToolHooks};
use kagent_core::permission::{Decision, PermissionEngine, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCall};
use kagent_core::remote::Mode;
use kagent_core::tool::Tool;
use kagent_core::tools::shell::Shell;
use serde_json::{json, Value};

use crate::allow_list::{AllowStore, FILE};
use crate::settings::{parse_overrides, Settings};

fn load(file: Value) -> anyhow::Result<Settings> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, file.to_string()).unwrap();
    Settings::load(&path)
}

fn tools() -> Vec<String> {
    ["shell", "read_file", "write_file"].map(String::from).to_vec()
}

/// What the engine of a daemon started with these settings says to a shell call that changes something.
fn shell_call(s: &Settings) -> Decision {
    let engine = PermissionEngine::new(s.permission_mode, vec![]);
    engine.set_overrides(parse_overrides(&s.tool_overrides, &tools()));
    engine.evaluate("s", "shell", &Shell::new().assess(&json!({"command": "touch x"})))
}

/// The notices the owner gets, as text.
fn told(s: &Settings) -> Vec<String> {
    s.problems(&tools())
        .iter()
        .map(|p| match p.event() {
            AgentEvent::Notice { level, text, key: Some(_), .. } if level == "warn" => text,
            other => panic!("not a keyed warning: {other:?}"),
        })
        .collect()
}

/// The daemon does not start on these (`boot/stores.rs`): nothing runs with a guard dropped.
#[test]
fn a_damaged_value_stops_the_load() {
    let damaged = [json!({"permissionMode": "readonly"}), json!({"toolOverrides": {"shell": 5}}), json!({"toolOverrides": ["shell"]})];
    for file in damaged {
        assert!(load(file.clone()).is_err(), "{file}");
    }
    let good = load(json!({"permissionMode": "read-only", "toolOverrides": {"shell": "deny"}})).unwrap();
    assert!(told(&good).is_empty(), "the well written file loads and nothing is said: {:?}", told(&good));
    assert!(told(&Settings::defaults()).is_empty(), "nor of a new file");
}

#[test]
fn a_misspelt_override_denies_and_is_said() {
    for (file, says) in [
        (json!({"permissionMode": "full", "toolOverrides": {"shell": "Deny"}}), None),
        (json!({"permissionMode": "full", "toolOverrides": {"shell": " DENY "}}), None),
        (json!({"permissionMode": "full", "toolOverrides": {"shell": "denny"}}), Some("\"toolOverrides.shell\" is \"denny\", not allow, ask or deny")),
        (json!({"permissionMode": "full", "toolOverrides": {"shell": "alow"}}), Some("The tool is denied")),
        (json!({"permissionMode": "full", "toolOverrides": {"Shell": "deny"}}), Some("names no tool (did you mean \"shell\"?)")),
        (json!({"permissionMode": "full", "toolOverrides": {"shel": "deny", "shell": "allow"}}), Some("It counts for \"shell\"")),
        (json!({"permissionMode": "full", "toolOverride": {"shell": "deny"}}), Some("\"toolOverride\" is not a setting KAgent knows (did you mean \"toolOverrides\"?)")),
        (json!({"permissionMode": "full", "toolOverride": {"shell": "deny"}, "toolOverrides": {"shell": "allow"}}), Some("What it denies or asks for is in force")),
    ] {
        let s = load(file.clone()).unwrap();
        assert!(matches!(shell_call(&s), Decision::Deny { .. }), "{file}: {:?}", shell_call(&s));
        let told = told(&s);
        match says {
            Some(words) => assert!(told.iter().any(|t| t.starts_with("settings.json: ") && t.contains(words)), "{file}: {told:?}"),
            None => assert!(told.is_empty(), "{file}: only the case differs: {told:?}"),
        }
    }
    // What a misspelt key would allow is not allowed.
    for file in [json!({"toolOverride": {"shell": "allow"}}), json!({"toolOverrides": {"Shell": "allow"}})] {
        let s = load(file.clone()).unwrap();
        assert!(matches!(shell_call(&s), Decision::Ask { .. }), "{file}: {:?}", shell_call(&s));
    }
    // The control: a well written `ask` asks, and a tool of an MCP server is not called unknown.
    let s = load(json!({"permissionMode": "full", "toolOverrides": {"shell": "ask", "mcp__files__write": "deny"}})).unwrap();
    assert!(matches!(shell_call(&s), Decision::Ask { .. }) && told(&s).is_empty(), "{:?}", told(&s));
}

#[test]
fn a_misspelt_permission_mode_is_read_only_and_a_misspelt_privilege_is_none() {
    for file in [json!({"permisionMode": "read-only"}), json!({"permisionMode": "full"}), json!({"permisionMode": "ask", "permissionMode": "full"})] {
        let s = load(file.clone()).unwrap();
        assert_eq!(s.permission_mode, PermissionMode::ReadOnly, "{file}");
        assert!(told(&s)[0].contains("\"permisionMode\" is not a setting KAgent knows (did you mean \"permissionMode\"?)"), "{:?}", told(&s));
    }
    // The owner's change on the screen counts at once.
    let mut s = load(json!({"permisionMode": "ask"})).unwrap();
    s.patch(json!({"permissionMode": "trusted"})).unwrap();
    assert_eq!(s.permission_mode, PermissionMode::Trusted);
    assert_eq!(load(json!({"privilige": "none"})).unwrap().privilege_method(), kagent_core::tool::PrivilegeMethod::None);
}

/// A key close to none is said too, and kept in the file.
#[test]
fn an_unknown_key_is_said_and_kept() {
    let s = load(json!({"somethingOfALaterVersion": 1})).unwrap();
    assert_eq!(told(&s), ["settings.json: \"somethingOfALaterVersion\" is not a setting KAgent knows. It is not used."]);
    assert!(s.extra.contains_key("somethingOfALaterVersion"));
}

fn hub(s: Settings, dir: &std::path::Path) -> crate::hooks::HookHub {
    let audit = std::sync::Arc::new(kagent_core::audit::AuditLog::open(&dir.join("audit.jsonl")).unwrap());
    crate::hooks::HookHub::new(std::sync::Arc::new(std::sync::RwLock::new(s)), dir.join("settings.json"), audit, tokio::sync::broadcast::channel(8).0)
}

/// Hooks that cannot be read: the daemon starts, and every call asks, for one of them may have guarded it.
#[tokio::test]
async fn hooks_that_cannot_be_read_make_every_call_ask() {
    let good = json!({"id": "hook_1", "event": "PreToolUse", "command": "true"});
    let damaged = [
        json!({"hook": {"events": {}}}),
        json!({"hooks": {"events": {"PreTooluse": []}}}),
        json!({"hooks": {"event": {}}}),
        json!({"hooks": "off"}),
        json!({"hooks": {"events": {"PreToolUse": [{"id": "h1", "event": "PreToolUse", "comand": "true"}]}}}),
        json!({"hooks": {"events": {"PreToolUse": [{"id": "h1", "event": "PreToolUse", "command": "true", "enabled": "yes"}]}}}),
    ];
    let dir = tempfile::tempdir().unwrap();
    for name in ["shell", "read_file"] {
        let call = ToolCall { id: "c1".into(), name: name.into(), input: json!({"command": "ls"}) };
        let assessment = Shell::new().assess(&call.input);
        for file in &damaged {
            let mut s = load(file.clone()).unwrap();
            assert!(told(&s).iter().any(|t| t.contains("every tool call asks")), "{file}: {:?}", told(&s));
            // Another setting can still be changed; the damaged section stays as the owner wrote it.
            s.patch(json!({"maxIterations": 12})).unwrap();
            let hub = hub(s, dir.path());
            let said = hub.pre("s", &call, &assessment).await;
            assert_eq!(said.verdict, HookVerdict::Ask, "{file}");
            assert!(said.reason.contains("cannot be read"), "{}", said.reason);
            let refused = hub.create(json!({"event": "Stop", "command": "/bin/true"})).unwrap_err();
            assert!(refused.2.contains("correct the file"), "a save from the page would drop what is there: {}", refused.2);
        }
        let hub = hub(load(json!({"hooks": {"events": {"PreToolUse": [good]}}})).unwrap(), dir.path());
        assert_eq!(hub.pre("s", &call, &assessment).await.verdict, HookVerdict::Allow, "the control");
    }
    // A hook that denies still denies next to a misspelt key.
    let deny = json!({"id": "hook_1", "event": "PreToolUse", "command": "exit 2", "shell": "sh"});
    let hub = hub(load(json!({"hook": {}, "hooks": {"events": {"PreToolUse": [deny]}}})).unwrap(), dir.path());
    let call = ToolCall { id: "c1".into(), name: "shell".into(), input: json!({"command": "ls"}) };
    assert_eq!(hub.pre("s", &call, &Shell::new().assess(&call.input)).await.verdict, HookVerdict::Deny);
}

#[test]
fn a_network_guard_that_cannot_be_read_blocks_nothing_and_is_said() {
    let blocking = |v: Value| crate::net::guard::settings::blocking(&load(v).unwrap()).enabled;
    assert!(blocking(json!({"netguard": {"blocking": {"enabled": true}}})), "the control: well written settings are read");
    for file in [
        json!({"netguard": {"enabld": false, "blocking": {"enabled": true}}}),
        json!({"netguard": {"blocking": {"enabled": true, "nonsense": 1}}}),
        json!({"netguard": {"enabled": "no", "blocking": {"enabled": true}}}),
        json!({"netguard": "off", "mikrotik": {"containment": true}}),
        json!({"netgard": {"blocking": {"enabled": false}}, "netguard": {"blocking": {"enabled": true}}}),
    ] {
        assert!(!blocking(file.clone()), "{file}");
        let told = told(&load(file.clone()).unwrap());
        assert!(told.iter().any(|t| t.contains("locking at the router is off")), "{file}: {told:?}");
    }
}

#[test]
fn damaged_remote_settings_leave_remote_access_off_and_are_said() {
    let good = load(json!({"remote": {"mode": "lan", "address": "192.168.1.10"}})).unwrap();
    assert_eq!(crate::remote::mode(&good), Mode::Lan, "the control: well written settings are read");
    assert!(told(&good).is_empty());
    for remote in [json!({"mode": "lann"}), json!({"mode": "lan", "adress": "192.168.1.10"}), json!({"mode": "lan", "port": "x"}), json!("lan")] {
        let s = load(json!({ "remote": remote })).unwrap();
        assert_eq!(crate::remote::mode(&s), Mode::Off, "{remote}");
        assert!(told(&s)[0].contains("remote access cannot be read"), "{:?}", told(&s));
    }
}

/// An entry with a misspelt field matches nothing (without the field it would match another command), the others stay, the file keeps it,
/// and the owner is told.
#[test]
fn a_misspelt_field_of_an_allow_list_entry_is_refused_and_said() {
    let program = std::fs::canonicalize("/usr/bin/hostname").unwrap();
    let bad = json!({"id": "al_1", "program": program, "argz": [{"kind": "literal", "value": "-s"}]});
    assert!(serde_json::from_value::<kagent_core::allowlist::Entry>(bad.clone()).is_err());
    let good = json!({"id": "al_2", "program": program, "args": [{"kind": "literal", "value": "-f"}]});
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    std::fs::write(&path, json!({"version": 1, "entries": [bad, good], "entrys": []}).to_string()).unwrap();
    let store = AllowStore::open(dir.path());
    assert!(store.check("hostname")["entry"].is_null(), "the bare program");
    assert_eq!(store.check("hostname -f")["entry"], "al_2", "the other entry stays");
    let told: Vec<String> = store.problems().into_iter().map(|p| format!("{}: {}", p.file, p.text)).collect();
    assert!(told[0].contains("\"entrys\" is not a key of the file (did you mean \"entries\"?)"), "{told:?}");
    assert!(told[1].contains("the entry al_1 is not loaded: unknown field \"argz\" (did you mean \"args\"?)"), "{told:?}");
    let shown = store.view()["entries"].as_array().unwrap().iter().find(|e| e["id"] == "al_1").cloned().unwrap();
    assert!(shown["active"] == false && shown["refused"].as_str().unwrap().contains("argz"), "{shown}");
    // A save (here the count of a use) keeps it as it was written; the owner's Remove takes it out.
    kagent_core::allowlist::AllowSink::used(&*store, "al_2");
    let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(saved["entries"].as_array().unwrap().contains(&bad) && saved["entrys"].is_array(), "{saved}");
    store.remove("al_1").unwrap();
    assert!(AllowStore::open(dir.path()).problems().iter().all(|p| p.key != "al_1"));
}
