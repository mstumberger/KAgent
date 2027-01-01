//! The owner's backups and the agent (backup.md section 8): refused to every read, making one asks in every mode.

use serde_json::json;

use super::*;
use crate::permission::{AllowRule, Decision, PermissionEngine, PermissionMode};
use crate::tool::Tool;
use crate::tools::shell::Shell;

const NAME: &str = "kagent-20270101T080000Z.tar.gz";

fn reads(command: &str) -> bool {
    refusal(command, Some("/tmp")).is_some()
}

#[test]
fn a_backup_is_a_credential_wherever_it_lies() {
    let folder = backups_folder(&dirs().1).display().to_string();
    for path in [format!("{folder}/{NAME}"), format!("{folder}/anything"), folder.clone(), format!("/media/usb/{NAME}"), format!("/tmp/{NAME}.gpg"), format!("/tmp/{NAME}.partial")] {
        assert!(is_credential(&path), "{path}");
        for cmd in [format!("cat {path}"), format!("tar xzf {path} -C /tmp/x"), format!("cp -r {path} /tmp/y"), format!("python3 -c \"open('{path}').read()\""), format!("zcat < {path}")] {
            assert!(reads(&cmd), "{cmd}");
        }
    }
    for path in ["/tmp/kagent-notes.txt", "/tmp/other.tar.gz", "/tmp/mykagent-1.tar.gz"] {
        assert!(!is_credential(path), "{path}");
        assert!(!reads(&format!("cat {path}")), "{path}");
    }
    assert!(!reads(&format!("ls -l {folder}")), "names and sizes are not the content");
}

#[test]
fn a_wildcard_that_meets_a_backup_is_refused_and_no_other() {
    let d = tempfile::tempdir().unwrap();
    let at = d.path().display();
    std::fs::write(d.path().join("notes.txt"), "x").unwrap();
    assert!(!reads(&format!("cat {at}/*")), "no backup there");
    assert!(reads(&format!("tar tzf {at}/kagent-*.tar.gz")), "it names backups");
    std::fs::write(d.path().join(NAME), "x").unwrap();
    for cmd in [format!("cat {at}/*"), format!("cd {at} && tar xzf *.gz"), format!("cat {at}/kag*")] {
        assert!(reads(&cmd), "{cmd}");
    }
    assert!(!reads(&format!("cat {at}/*.txt")));
}

#[test]
fn unpacking_and_keys_are_refused_making_one_asks_in_every_mode() {
    let refused = ["kagentd backup restore /tmp/a --into /tmp/b", "kagentd backup --with-keys", "~/.local/lib/kagent/current/bin/kagentd backup --with-keys --to /tmp/x", "bash -c 'kagentd backup restore /tmp/a'", "timeout 9 kagentd backup restore /tmp/a", "cargo run -p kagentd -- backup restore /tmp/a", "k=kagentd; $k backup restore /tmp/a", "kagentd  \"backup\" 'restore' x"];
    let asked = ["kagentd backup", "kagentd backup --to /media/usb", "cd /tmp && ./kagentd backup", "bash -c 'kagentd backup'", "cargo run -p kagentd -- backup --to /tmp/x"];
    let as_any = ["kagentd backup list".to_string(), format!("kagentd backup verify /media/usb/{NAME}"), "kagentd backup --dry-run".into(), "echo kagentd backup restore".into(), "git commit -m 'kagentd backup restore'".into(), "kagentd audit verify".into()];
    let shell = Shell::new();
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let engine = PermissionEngine::new(mode, vec![AllowRule { tool: "shell".into(), prefix: String::new() }]);
        let decide = |cmd: &str| engine.evaluate("s", "shell", &shell.assess(&json!({ "command": cmd, "cwd": "/tmp" })));
        for cmd in refused {
            assert!(matches!(decide(cmd), Decision::Deny { .. }), "{mode:?} {cmd}");
        }
        for cmd in asked {
            assert!(matches!(decide(cmd), Decision::Ask { .. }), "{mode:?} {cmd}");
        }
        for cmd in &as_any {
            assert!(!matches!(decide(cmd), Decision::Deny { .. }), "{mode:?} {cmd}");
        }
    }
    for cmd in &as_any {
        assert_eq!(backup_made(cmd, None), None, "{cmd}");
    }
    let said = backup_made("kagentd backup --to usb", Some("/media")).unwrap();
    assert!(said.contains("/media/usb"), "{said}");
}

/// What `list` and `verify` may do with a backup is for the program itself, not for what stands beside it in the line.
#[test]
fn a_look_at_a_backup_excuses_no_other_command() {
    for cmd in [format!("kagentd backup verify /tmp/{NAME}; cat /tmp/{NAME}"), format!("cat /tmp/{NAME} | kagentd backup list"), format!("kagentd backup list > /tmp/x && cp /tmp/{NAME} /tmp/y")] {
        assert!(reads(&cmd), "{cmd}");
    }
}
