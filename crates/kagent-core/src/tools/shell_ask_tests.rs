//! #309 (tools.md section 5; security work): an install and a search of the whole disk ask in every permission mode, `full` and
//! `trusted` included, whatever an `allow` override, a session allowance or an allow-list match says. The commands are the owner's
//! session of 2026-12-19, where they ran in `full` without a card.

use serde_json::json;

use super::shell::Shell;
use crate::permission::{AllowRule, Decision, Origin, PermissionEngine, PermissionMode, ToolOverride};
use crate::tool::Tool;

fn asks(cmd: &str, reason_has: &str) {
    let a = Shell::new().assess(&json!({"command": cmd}));
    assert!(a.full_asks && !a.read_only && a.needs_approval, "{cmd}: {a:?}");
    for mode in [PermissionMode::Ask, PermissionMode::Trusted, PermissionMode::Full] {
        let e = PermissionEngine::new(mode, vec![]);
        // The owner's looser words do not answer it: an `allow` override, "allow for this session", an allow-list match.
        e.set_overrides([("shell".to_string(), ToolOverride::Allow)].into());
        e.add_session_rule("s", AllowRule { tool: "shell".into(), prefix: String::new() });
        for decision in [e.evaluate("s", "shell", &a), e.evaluate_listed("s", "shell", &a, Origin::Chat, Some("al_x")), e.evaluate_from("s", "shell", &a, Origin::Voice)] {
            match decision {
                Decision::Ask { reason } => assert!(reason.contains(reason_has), "{mode:?} {cmd}: {reason}"),
                d => panic!("{mode:?} {cmd}: must ask, got {d:?}"),
            }
        }
    }
}

#[test]
fn installs_ask_in_every_mode_and_name_the_package() {
    asks("apt-get install -y carla 2>&1 | tail -5", "installs software (apt-get: carla)");
    asks("flatpak install flathub org.kde.carla 2>&1 | tail -5 || echo \"flatpak install failed or not available\"", "installs software (flatpak: flathub, org.kde.carla)");
    asks("dnf install -y carla", "(dnf: carla)");
    asks("pacman -S carla", "(pacman: carla)");
    asks("snap install carla", "(snap: carla)");
    asks("pip install --user rich", "(pip: rich)");
    asks("npm install -g typescript", "(npm: typescript)");
    asks("mkdir -p ~/x && cd ~/x && apt install carla", "(apt: carla)");
}

#[test]
fn whole_disk_searches_ask_in_every_mode_even_when_read_only() {
    // `find / -name x` was read-only and ran without a card in every mode, `ask` too.
    asks("find / -name carla", "searches the whole disk");
    asks("find / -name \"carla*\" -type f 2>/dev/null | head -10", "searches the whole disk");
    asks("which carla 2>/dev/null || echo \"carla not found in PATH\"; find / -name \"carla\" -type f 2>/dev/null | head -5", "searches the whole disk");
}

#[test]
fn queries_and_narrow_searches_are_unchanged() {
    let t = Shell::new();
    for cmd in ["apt list --installed", "apt-cache search carla", "find /usr -name vst", "dpkg -l"] {
        let a = t.assess(&json!({"command": cmd}));
        assert!(!a.full_asks && a.read_only, "{cmd}: {a:?}");
    }
    // A root install keeps the root reason (it asks every time already).
    let a = t.assess(&json!({"command": "sudo apt install carla"}));
    assert!(a.privileged && !a.full_asks, "{a:?}");
    let e = PermissionEngine::new(PermissionMode::Full, vec![]);
    let a = t.assess(&json!({"command": "mkdir -p /tmp/carla-test && cp a /tmp/carla-test/"}));
    assert!(matches!(e.evaluate("s", "shell", &a), Decision::Allow { .. }), "an ordinary change stays what full allows");
}
