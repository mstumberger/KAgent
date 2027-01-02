//! The refusal of a command that reads the desktop keyring (secret-request.md section 9; security work): KAgent's own tokens and the
//! secrets the owner typed for the agent are kept there, and a command must not fetch them past their guards. It covers the keyring's
//! own programs and a D-Bus call to the Secret Service; a program that speaks D-Bus by itself is not seen.

use super::boundary::INSTEAD;
use crate::safety::shape::{line, variants};

/// Programs whose purpose is to read or write the keyring.
const READERS: &[&str] = &["secret-tool", "kwallet-query", "kwalletcli", "keyring", "pass", "gnome-keyring-daemon", "seahorse"];
/// Programs that call any D-Bus service.
const BUS: &[&str] = &["busctl", "gdbus", "dbus-send", "qdbus", "qdbus6", "dbus-monitor"];
/// The names the keyring answers under.
const SERVICES: &[&str] = &["org.freedesktop.secrets", "org.freedesktop.secret", "org.kde.kwalletd", "org.gnome.keyring"];

/// Why `command` is refused for reading the keyring.
pub fn refusal(command: &str) -> Option<String> {
    let reads = variants(command, &[]).iter().any(|text| {
        let line = line(text);
        line.cmds.iter().any(|c| {
                let name = c.name.rsplit('/').next().unwrap_or(&c.name);
                let names_service = c.args.iter().any(|a| SERVICES.iter().any(|s| a.text.to_lowercase().contains(s)));
            READERS.contains(&name) || (BUS.contains(&name) && names_service)
        })
    });
    reads.then(|| format!("refused: this reads the desktop keyring, where KAgent's credentials and the secrets the owner typed are kept. {INSTEAD}."))
}

#[cfg(test)]
mod tests {
    use super::refusal;

    #[test]
    fn the_keyrings_programs_and_a_call_to_the_secret_service_are_refused() {
        for bad in [
            "secret-tool lookup app kagent kind agent-secret id shop-api",
            "/usr/bin/secret-tool search --all app kagent",
            "echo x; secret-tool lookup app kagent",
            "x=$(secret-tool lookup app kagent kind provider)",
            "busctl --user call org.freedesktop.secrets /org/freedesktop/secrets org.freedesktop.Secret.Service SearchItems",
            "gdbus call --session --dest org.freedesktop.secrets --object-path /org/freedesktop/secrets/collection/login",
            "dbus-send --session --dest=org.freedesktop.secrets --print-reply /org/freedesktop/secrets",
            "kwallet-query -r key kdewallet",
        ] {
            assert!(refusal(bad).is_some(), "{bad}");
        }
        for fine in ["ls -la", "busctl --user list", "gdbus introspect --session --dest org.freedesktop.Notifications --object-path /", "grep secret-tool notes.txt", "echo org.freedesktop.secrets"] {
            assert!(refusal(fine).is_none(), "{fine}");
        }
    }
}
