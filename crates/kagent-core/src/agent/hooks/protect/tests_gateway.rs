//! Remote access and the agent (remote.md section 3.3): its files and its ports are refused, its unit and its program get a card.

use serde_json::json;

use super::*;
use crate::permission::{AllowRule, Decision, PermissionEngine, PermissionMode};
use crate::tool::Tool;
use crate::tools::change::WriteFile;
use crate::tools::shell::Shell;

fn config() -> String {
    dirs().0.display().to_string()
}

fn reads(command: &str) -> bool {
    boundary::credential_refusal(command, Some("/tmp")).is_some()
}

fn calls(command: &str) -> bool {
    own_api::refusal(command).is_some()
}

#[test]
fn the_files_of_remote_access_are_credentials_and_protected() {
    let c = config();
    for file in ["gateway-key.json", "remote-devices.json", "remote-push.secret", "gateway/gateway-key.secret", "gateway/tls.key", "gateway/device-ca.key", "gateway/../gateway/x", "gateway/a/later/one"] {
        let path = format!("{c}/{file}");
        assert!(is_credential(&path) && is_protected(&path), "{path}");
        for cmd in [format!("cat {path}"), format!("cd {c} && head -c 9 {file}"), format!("X=$(cat '{path}')"), format!("cp /tmp/x {path}"), format!("cat < {path}"), format!("python3 -c \"print(open('{path}').read())\"")] {
            assert!(reads(&cmd), "{cmd}");
        }
        assert!(protected_command(&format!("echo x > {path}"), None), "{path}");
    }
    assert!(!is_credential(&format!("{c}/gateway-notes.txt")) && !is_credential("/tmp/gateway-key.json") && !is_credential(&format!("{c}/gatewayx/tls.key")));
}

/// The folder counts with every file in it, whatever its name, in each shape of token-guard.md section 2.
#[test]
fn the_folder_is_covered_as_a_whole() {
    let c = config();
    let (up, name) = c.rsplit_once('/').unwrap();
    let missed: Vec<String> = [
        // Wildcards, braces and what is built at run time.
        format!("cat {c}/gateway/*"),
        format!("cat {c}/gateway/tls*"),
        format!("cat {c}/gatew*"),
        format!("cat {c}/gatew*/unknown.pem"),
        format!("cat {c}/*/tls.key"),
        format!("cat {up}/*/gateway/unknown.pem"),
        format!("cat {c}/{{gateway,agents}}/unknown.pem"),
        format!("cat {c}/gateway/$(echo unknown)"),
        format!("cat {up}/**/tls.key"),
        format!("cat {c}/gateway/**/unknown.pem"),
        // Another folder first, and a start nobody knows.
        format!("cd {c}/gateway && cat unknown.pem"),
        format!("cd {c}/gateway; cat *"),
        format!("env -C {c}/gateway cat unknown.pem"),
        format!("cat $X/{name}/gateway/unknown.pem"),
        format!("D={c}/gateway; cat $D/unknown.pem"),
        // Whole folders.
        format!("tar cf /tmp/x {c}/gateway"),
        format!("cp -r {c}/gateway /tmp/x"),
        format!("ln -s {c}/gateway /tmp/x"),
        format!("grep -r . {c}/gateway"),
        format!("cd {c}/gateway && tar cf /tmp/x ."),
        format!("rsync -a {c}/gateway/ /tmp/x"),
        format!("docker run -v {c}/gateway:/x image"),
        format!("find {c}/gateway -type f -exec cat {{}} +"),
        format!("find {up} -name tls.key -exec cat {{}} +"),
        format!("find {c}/gateway | xargs cat"),
        // Interpreters that put the path together.
        format!("python3 -c \"import os; print(open(os.path.join('{c}', 'gateway', 'unknown.pem')).read())\""),
        format!("python3 -c \"from pathlib import Path; print((Path('{c}') / 'gateway' / 'tls.key').read_text())\""),
        format!("node -e \"require('fs').readdirSync('{c}/gateway')\""),
        format!("python3 -c \"import os; print(open(os.environ['H'] + '/{name}/gateway/unknown.pem').read())\""),
    ]
    .into_iter()
    .filter(|cmd| !reads(cmd))
    .collect();
    assert!(missed.is_empty(), "must be refused: {missed:#?}");
    let hit: Vec<String> = [
        format!("ls -la {c}/gateway"),
        format!("stat {c}/gateway/tls.key"),
        format!("cat {c}/gateway-notes.txt"),
        format!("cat {c}/skills/*/SKILL.md"),
        "cat ~/project/gateway/main.rs".into(),
        "cat ~/project/**/main.rs".into(),
        "cat ~/**/main.rs".into(),
        "tar cf /tmp/x ~/project/gateway".into(),
        "git commit -m \"The gateway/tls.key file is made once\"".into(),
    ]
    .into_iter()
    .filter(|cmd| reads(cmd))
    .collect();
    assert!(hit.is_empty(), "must run: {hit:#?}");
}

#[test]
fn the_unit_is_protected_and_a_command_that_names_the_program_asks() {
    for path in ["/home/o/.config/systemd/user/kagent-gateway.service", "/etc/systemd/user/kagent-gateway.service.d/x.conf"] {
        assert!(is_protected(path), "{path}");
    }
    assert!(!is_protected("/home/o/.config/systemd/user/other.service") && !is_protected("/home/o/src/kagent-gateway/main.rs"));
    for cmd in ["systemctl --user restart kagent-gateway", "~/.local/bin/kagent-gateway --help", "pkill 'kagent-'gateway", "cat kagent\\-gateway.service", "P=gateway; pkill kagent-$P", "cp /tmp/x ~/.local/bin/kagent-gateway"] {
        assert!(protected_command(cmd, None), "{cmd}");
        assert_eq!(refusal(cmd, None), None, "a card, not a refusal: {cmd}");
    }
    assert!(protected_command(&format!("rm {}/kagent-g*", gateway::unit_file(&home()).parent().unwrap().display()), None), "the unit by a wildcard");
    assert!(!protected_command("systemctl --user status other.service", None));
    let why = change_reason(&protected_change("systemctl --user stop kagent-gateway", None).unwrap());
    assert!(why.starts_with("names kagent-gateway, "), "{why}");
}

/// By the rule of the own port: an address, in every form it can be written in, and never the digits alone.
#[test]
fn a_call_to_a_port_of_the_gateway_is_refused_as_the_own_api() {
    let missed: Vec<&str> = [
        "curl -k https://127.0.0.1:7443/api/state",
        "curl -k https://localhost:7444/",
        "curl -k https://192.168.1.2:7443/",
        "curl -k https://3232235778:7443/",
        "curl -k https://10.8.0.1:7443/",
        "curl -k https://100.64.3.4:7443/",
        "curl -k 'https://[fd00::1]:7443/'",
        "curl -k 'https://[::ffff:192.168.1.2]:7443/'",
        "nc 192.168.1.2 7444",
        "openssl s_client -connect 192.168.1.2:7443",
        "P=7443; curl https://192.168.1.2:$P/",
        "bash -c 'curl -k https://192.168.1.2:7443/'",
        "exec 3<>/dev/tcp/192.168.1.2/7443",
        "python3 -c \"import socket; socket.create_connection(('192.168.1.2', 7443))\"",
    ]
    .into_iter()
    .filter(|c| !calls(c))
    .collect();
    assert!(missed.is_empty(), "must be refused: {missed:#?}");
    let hit: Vec<&str> = [
        "kill 17443",
        "kill 7443",
        "echo 74430",
        "grep -rn 7443 src",
        "ss -ltn | grep 7443",
        "git commit -m 'Port: https://192.168.1.2:7443 stays'",
        "curl http://127.0.0.1:18443/",
        "curl https://192.168.1.2:8443/items/7443",
        "curl https://example.org:7443/",
        "curl https://8.8.8.8:7443/",
        // The own port is on loopback only.
        "curl http://192.168.1.5:7878/",
    ]
    .into_iter()
    .filter(|c| calls(c))
    .collect();
    assert!(hit.is_empty(), "must run: {hit:#?}");
    gateway::set_ports(vec![18443]);
    let set = ["curl https://127.0.0.1:18443/", "nc 192.168.1.2 7443"].map(calls);
    gateway::set_ports(Vec::new());
    assert_eq!(set, [true; 2], "the port now set, and the defaults still");
}

#[test]
fn a_write_and_a_command_that_names_the_program_ask_in_every_mode_even_over_a_rule() {
    let c = config();
    let unit = "~/.config/systemd/user/kagent-gateway.service";
    let asked = [
        ("write_file", WriteFile::new().assess(&json!({"path": format!("{c}/remote-devices.json"), "content": "{}"}))),
        ("write_file", WriteFile::new().assess(&json!({"path": unit, "content": "x"}))),
        ("shell", Shell::new().assess(&json!({"command": "systemctl --user disable kagent-gateway"}))),
    ];
    let refused = [format!("cat {c}/gateway/gateway-key.secret"), format!("cat {c}/remote-devices.json"), "curl -k https://127.0.0.1:7443/api/state".into()].map(|command| Shell::new().assess(&json!({"command": command})));
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let engine = PermissionEngine::new(mode, ["write_file", "shell"].map(|tool| AllowRule { tool: tool.into(), prefix: String::new() }).to_vec());
        for (tool, call) in &asked {
            assert!(call.destructive, "{tool} {}", call.summary);
            assert!(matches!(engine.evaluate("s", tool, call), Decision::Ask { .. }), "{mode:?} {tool} {}", call.summary);
        }
        for call in &refused {
            assert!(matches!(engine.evaluate("s", "shell", call), Decision::Deny { .. }), "{mode:?} {}", call.summary);
        }
    }
}
