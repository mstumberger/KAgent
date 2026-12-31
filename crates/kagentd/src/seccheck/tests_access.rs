//! Who may change the list and start a check (security-checks.md sections 4, 11 and 14), and the source rule of section 2.

use serde_json::json;

use super::test_rig::rig;
use crate::remote::class::{of, of_body, Class};

#[test]
fn put_settings_changes_the_switch_and_cloud_reports_only() {
    let r = rig();
    let providers = std::sync::Arc::new(kagent_providers::ProviderStore::load(r.dir.path().join("providers.json"), kagent_providers::ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let path = r.dir.path().join("settings.json");
    let put = |v| crate::settings_apply::patch_and_save(&r.settings, &providers, &path, v, |_| {}).map(|_| ()).map_err(|e| e.2);
    r.site("example.org");
    for body in [json!({"seccheck": {"targets": []}}), json!({"seccheck": {"enabled": false, "targets": []}}), json!({"seccheck": null}), json!({"seccheck": {"other": 1}})] {
        assert!(put(body.clone()).is_err(), "{body}");
    }
    assert_eq!(r.sec.config().targets.len(), 1);
    put(json!({"seccheck": {"cloudReports": true}})).unwrap();
    // As `api::put_settings` seals it.
    r.sec.seal_current();
    assert!(r.sec.config().cloud_reports && r.sec.config().enabled && r.sec.config().targets.len() == 1);
}

#[test]
fn the_settings_tool_sees_the_switch_only_and_the_section_is_protected() {
    let r = rig();
    r.site("example.org");
    let view = crate::settings_tool::keys::full_view(&r.settings.read().unwrap());
    assert_eq!(view["seccheck"], json!({"enabled": true}));
    assert!(crate::settings_tool::keys::PROTECTED_KEYS.contains(&"seccheck"));
}

#[test]
fn a_paired_phone_is_refused_every_route_and_the_setting_even_with_a_step_up() {
    let routes = [("GET", "/seccheck"), ("POST", "/seccheck/settings/confirm"), ("POST", "/seccheck/targets"), ("DELETE", "/seccheck/targets/{id}"), ("POST", "/seccheck/targets/{id}/verify"), ("POST", "/seccheck/targets/{id}/run"), ("POST", "/seccheck/targets/{id}/decoys"), ("POST", "/seccheck/targets/{id}/audit"), ("POST", "/seccheck/targets/{id}/cloud-code"), ("DELETE", "/seccheck/targets/{id}/decoys"), ("POST", "/seccheck/runs/{id}/stop"), ("GET", "/seccheck/runs/{id}"), ("GET", "/seccheck/findings"), ("GET", "/seccheck/guide"), ("POST", "/seccheck/findings/{id}/state"), ("GET", "/seccheck/findings/{id}/evidence/{sha}"), ("POST", "/seccheck/findings/{id}/retest"), ("POST", "/seccheck/findings/{id}/ticket"), ("GET", "/seccheck/findings/{id}/export"), ("GET", "/seccheck/targets/{id}/export")];
    for (method, route) in routes {
        assert!(matches!(of(method, route), Class::Refused(_)), "{method} {route}");
    }
    assert!(matches!(of_body("/api/settings", br#"{"seccheck":{"enabled":true}}"#), Class::Refused(_)));
}

#[test]
fn a_new_target_is_off_the_list_of_outside_agents_and_live_voice() {
    assert!(crate::agent_api::allow::never("security_check"));
    assert!(kagent_core::permission::voice_work::NOT_LIVE_TOOLS.contains(&"security_check"));
}

/// The lines of the module that may give a program an argument or parse an address: each takes a constant or the target's own value.
const ALLOWED: [(&str, &str, &str); 5] = [
    ("git.rs", "gitread::command(boxed, dir, sub, args)", "git in the sandbox: the folder of the target, a subcommand and flags that are constants of the module"),
    ("host.rs", "Url::parse(&format!(\"https://{name}/\"))", "the name the owner is registering, to normalise it; nothing is sent"),
    ("proof.rs", "Url::parse(&address)", "the fixed well-known path on the registered target's host"),
    ("site_fetch.rs", "Url::parse(&format!(\"{scheme}://", "the registered target's host on port 443 or 80, a path of a check's fixed table, sent to the judged addresses"),
    ("server_ssh.rs", "command.args(&arguments)", "ssh with the fixed options of section 18.1; the one variable is the registered alias, after `--`"),
];

/// The one file that starts ssh, and the two words it needs for that: it starts the program, and `sh` is the fixed remote command.
/// Reason: section 18.1 V1. Every other file of the module is held to the rule.
const SSH_RUNNER: (&str, [&str; 2]) = ("server_ssh.rs", ["Command::new", "\"sh\""]);

/// Section 2: no program but the hardened git, and no address but the one of a registered host.
#[test]
fn the_module_builds_no_command_line_and_no_address_of_its_own() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/seccheck");
    let mut addresses = Vec::new();
    let mut used = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with("test") {
            continue;
        }
        let code = std::fs::read_to_string(&path).unwrap();
        // `tokio::process::Command::from` takes the command `gitsafe` built.
        for word in ["Command::new", "\"sh\""] {
            assert!(!code.contains(word) || (name == SSH_RUNNER.0 && SSH_RUNNER.1.contains(&word)), "{name}: {word}");
        }
        for line in code.lines().filter(|l| [".arg(", ".args(", "Url::parse(", "gitread::command("].iter().any(|w| l.contains(w))) {
            let allowed = ALLOWED.iter().position(|(file, part, _)| *file == name && line.contains(part));
            used.push(allowed.unwrap_or_else(|| panic!("{name}: not an allowed line: {line}")));
        }
        addresses.extend(code.lines().filter(|l| l.contains("format!(\"https://") || l.contains("format!(\"http://")).map(|_| name.clone()));
    }
    used.sort();
    assert_eq!(used, (0..ALLOWED.len()).collect::<Vec<_>>(), "a line of the list that is gone leaves the list");
    addresses.sort();
    // host.rs parses the name it is about to check; proof.rs asks the registered host.
    assert_eq!(addresses, ["host.rs", "proof.rs"]);
}
