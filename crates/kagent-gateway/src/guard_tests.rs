//! The agent's guards (remote.md section 3.3, `kagent_core::agent::hooks::protect`) know this program by the names it really uses: its
//! files, its unit, its program and its ports. A name that changes here or in the install script and not there fails.

use kagent_core::agent::hooks::protect::{dirs, gateway, is_credential, is_protected, protected_command, refusal};
use kagent_core::remote::{RemoteSection, FOLDER, KEY_FILE};
use serde_json::json;

use crate::identity::{DEVICE_CA, GATEWAY};
use crate::test_rig::Rig;

/// What the program reads and writes is the list the guards are asked about: nothing else is in its folder after a start.
#[test]
fn every_file_of_the_gateway_is_a_credential() {
    let names = [DEVICE_CA.cert_file, DEVICE_CA.key_file, KEY_FILE, GATEWAY.cert_file, GATEWAY.key_file];
    let rig = Rig::new(json!({"mode": "lan", "address": "127.0.0.1"}));
    rig.prepare().unwrap();
    assert_eq!(rig.names(), names);
    // `main.rs` takes the config folder from the same function.
    let folder = dirs().0.join(FOLDER);
    for name in names {
        let path = folder.join(name).display().to_string();
        assert!(is_credential(&path) && is_protected(&path), "{path}");
        assert!(refusal(&format!("cat {path}"), None).is_some() && protected_command(&format!("cp /tmp/x {path}"), None), "{path}");
    }
}

#[test]
fn the_program_and_the_unit_are_those_of_the_install_script() {
    assert_eq!(gateway::PROGRAM, env!("CARGO_PKG_NAME"));
    let scripts = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
    let read = |name: &str| std::fs::read_to_string(scripts.join(name)).unwrap();
    let (install, units) = (read("install.sh"), read("install-units.sh"));
    assert!(install.contains(&format!("gw_unit=\"$unitdir/{}\"", gateway::UNIT)));
    assert!(install.contains("unitdir=\"${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user\""));
    assert!(units.contains(&format!("ExecStart=$rel/bin/{} run", gateway::PROGRAM)));
    for path in [gateway::UNIT.to_string(), format!("{}.d/x.conf", gateway::UNIT), format!("default.target.wants/{}", gateway::UNIT)] {
        assert!(is_protected(&format!("~/.config/systemd/user/{path}")), "{path}");
    }
    // The release holds the program and the units an update puts back.
    assert!(install.contains("root=\"${KAGENT_INSTALL_ROOT:-$HOME/.local/lib/kagent}\""));
    if std::env::var_os("KAGENT_INSTALL_ROOT").is_none() {
        assert!(is_protected("~/.local/lib/kagent/x/bin/kagent-gateway") && is_protected("~/.local/lib/kagent/original/gateway-unit.file"));
    }
}

#[test]
fn the_ports_are_those_the_gateway_listens_on_without_a_setting() {
    let s = RemoteSection::default();
    for port in [s.port, s.pairing_port] {
        assert!(refusal(&format!("nc 192.168.1.5 {port}"), None).is_some(), "{port}");
    }
}
