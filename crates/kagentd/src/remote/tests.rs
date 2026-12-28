//! The key, the device list and the redaction (remote.md sections 6.1 and 7.5); the rig of the other test files.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use kagent_core::remote::ACKNOWLEDGEMENT;

use super::devices::{Device, DeviceFile, RevokedDevice, Standing};
use super::*;

pub const PHONE: &str = "d_1a2b3c4d";
pub const OLD_PHONE: &str = "d_00000001";

/// Stands in for systemd: what it was asked, and what it answers.
#[derive(Default)]
pub struct FakeUnit {
    pub asked: Mutex<Vec<String>>,
    /// The output of `show`.
    pub shows: Mutex<String>,
    pub fails: Mutex<Option<String>>,
}

impl unit::Unit for FakeUnit {
    fn systemctl(&self, args: &[&str]) -> Result<String, String> {
        if args[0] == "show" {
            return Ok(self.shows.lock().unwrap().clone());
        }
        self.asked.lock().unwrap().push(args.join(" "));
        self.fails.lock().unwrap().clone().map_or_else(|| Ok(String::new()), Err)
    }
}

pub struct Rig {
    pub unit: Arc<FakeUnit>,
    pub dir: tempfile::TempDir,
    pub remote: Arc<Remote>,
    pub settings: Arc<RwLock<Settings>>,
    pub events: broadcast::Receiver<AgentEvent>,
}

pub fn device(id: &str, name: &str) -> Device {
    Device { id: id.into(), name: name.into(), tls_key: "tls".into(), step_up_key: "su".into(), paired_at: chrono::Utc::now(), last_seen: Some(chrono::Utc::now()), failures: 0, failed_at: None, push: None }
}

/// A folder of its own with mode `lan`, one Paired device and one revoked, and no key.
pub fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    settings.write().unwrap().extra.insert("remote".into(), json!({"mode": "lan", "address": "192.168.1.5"}));
    let audit = Arc::new(AuditLog::open(&dir.path().join("audit.jsonl")).unwrap());
    let (tx, events) = broadcast::channel(64);
    let unit = Arc::new(FakeUnit::default());
    let remote = Remote::open(dir.path(), settings.clone(), audit, tx, Outside { unit: Some(unit.clone()), notifier: None });
    remote
        .devices
        .update(|f| {
            f.devices.push(device(PHONE, "Pixel"));
            f.revoked.push(RevokedDevice { id: OLD_PHONE.into(), name: "Old".into(), at: chrono::Utc::now(), cause: "window".into() });
            Ok::<_, String>(())
        })
        .unwrap();
    Rig { unit, dir, remote, settings, events }
}

impl Rig {
    /// Change the list of devices as it is in the file.
    pub fn list(&self, change: impl FnOnce(&mut DeviceFile)) {
        self.remote
            .devices
            .update(|f| {
                change(f);
                Ok::<_, String>(())
            })
            .unwrap();
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// `settings.remote` as a whole.
    pub fn section(&self, section: Value) {
        self.settings.write().unwrap().extra.insert("remote".into(), section);
    }

    /// Settings that are right in every mode, with this one.
    pub fn mode(&self, mode: Value) {
        self.section(json!({"mode": mode, "address": "192.168.1.5", "publicAcknowledgement": ACKNOWLEDGEMENT}));
    }

    /// Issue a key and read it where the Gateway reads it.
    pub fn issue(&self) -> String {
        self.remote.issue_key().unwrap();
        std::fs::read_to_string(self.file("gateway/gateway-key.secret")).unwrap()
    }

    pub fn audit_text(&self) -> String {
        std::fs::read_to_string(self.file("audit.jsonl")).unwrap()
    }

    /// The `data` of the audit records of kind `remote`.
    pub fn notes(&self) -> Vec<Value> {
        self.audit_text().lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|r| r["kind"] == "remote").map(|r| r["data"].clone()).collect()
    }
}

fn mode_of(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_key_is_in_the_gateways_file_only_and_the_daemon_keeps_its_hash() {
    let mut r = rig();
    assert!(!r.remote.key.exists() && !r.file("gateway").exists(), "nothing is made before the owner's click");
    let key = r.issue();
    assert!(key.starts_with("gk_") && key.len() == 67, "gk_ and 32 bytes in hex");
    assert!(r.remote.key.matches(&key));
    assert_eq!((mode_of(&r.file("gateway")), mode_of(&r.file("gateway/gateway-key.secret")), mode_of(&r.file("gateway-key.json"))), (0o700, 0o600, 0o600));
    let record: Value = serde_json::from_str(&std::fs::read_to_string(r.file("gateway-key.json")).unwrap()).unwrap();
    assert_eq!(record["hash"], crate::capture::keys::hash_of(&key));
    assert_eq!(record.as_object().unwrap().keys().collect::<Vec<_>>(), ["hash", "issuedAt"]);
    assert!(!record.to_string().contains(&key[3..]) && !r.audit_text().contains(&key[3..]) && !r.audit_text().contains(record["hash"].as_str().unwrap()));
    assert!(matches!(r.events.try_recv().unwrap(), AgentEvent::RemoteChanged));
    assert!(key::GatewayKey::load(r.dir.path()).matches(&key), "a restart of the daemon keeps it");
}


#[tokio::test]
async fn a_second_key_ends_the_first_and_a_revoke_ends_all() {
    let r = rig();
    let first = r.issue();
    let second = r.issue();
    assert!(first != second && !r.remote.key.matches(&first) && r.remote.key.matches(&second));
    assert!(!r.remote.key.matches("") && !r.remote.key.matches("gk_") && !r.remote.key.matches(&second[..66]) && !r.remote.key.matches(&second.to_uppercase()));
    assert_eq!(r.remote.revoke_key().await, Ok(Some(revoke::Stopped::default())));
    assert!(!r.remote.key.matches(&second) && !r.file("gateway-key.json").exists() && !r.file("gateway/gateway-key.secret").exists());
    assert_eq!(r.remote.revoke_key().await, Ok(None), "there is none any more");
    assert_eq!(r.remote.devices.standing(PHONE), Standing::Paired { name: "Pixel".into() }, "the devices stay listed");
    assert_eq!(r.notes().iter().map(|n| n["event"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["keyIssued", "keyIssued", "keyRevoked"]);
}

#[test]
fn a_key_that_cannot_be_written_leaves_none() {
    let r = rig();
    let old = r.issue();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::remove_dir_all(r.file("gateway")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), r.file("gateway")).unwrap();
    assert!(r.remote.issue_key().unwrap_err().contains("is not a folder"));
    assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0, "nothing goes through a link");
    assert!(!r.remote.key.exists() && !r.remote.key.matches(&old) && !r.file("gateway-key.json").exists());
}

#[test]
fn a_damaged_file_means_no_key_and_nobody_paired() {
    let r = rig();
    let key = r.issue();
    for bad in ["{", "{}", r#"{"hash": "", "issuedAt": "2027-01-10T19:02:11Z"}"#] {
        std::fs::write(r.file("gateway-key.json"), bad).unwrap();
        let k = key::GatewayKey::load(r.dir.path());
        assert!(!k.exists() && !k.matches(&key), "{bad}");
        assert!(r.file("gateway-key.damaged").exists() && !r.file("gateway-key.json").exists());
    }
    let two = DeviceFile { devices: vec![device(PHONE, "a"), device(PHONE, "b")], ..Default::default() };
    let odd = DeviceFile { devices: vec![device("d_../../x", "a")], ..Default::default() };
    for bad in ["[]".to_string(), json!(two).to_string(), json!(odd).to_string(), json!({"schemaVersion": 2, "devices": [device(PHONE, "a")]}).to_string()] {
        std::fs::write(r.file("remote-devices.json"), &bad).unwrap();
        assert_eq!(devices::Devices::load(r.file("remote-devices.json")).standing(PHONE), Standing::Unknown, "{bad}");
        assert!(r.file("remote-devices.damaged").exists() && !r.file("remote-devices.json").exists());
    }
}

#[test]
fn the_device_list_is_written_private_and_whole() {
    let r = rig();
    assert_eq!(mode_of(&r.file("remote-devices.json")), 0o600);
    let again = devices::Devices::load(r.file("remote-devices.json"));
    assert_eq!((again.standing(PHONE), again.standing(OLD_PHONE), again.standing("d_ffffffff")), (Standing::Paired { name: "Pixel".into() }, Standing::Revoked { name: "Old".into() }, Standing::Unknown));
    let add = |id: &str, name: &str| {
        again.update(|f| {
            f.devices.push(device(id, name));
            Ok::<_, String>(())
        })
    };
    add(OLD_PHONE, "Old again").unwrap();
    assert_eq!(again.standing(OLD_PHONE), Standing::Revoked { name: "Old".into() }, "a revoked id stays revoked");
    assert!(add(PHONE, "twice").is_err());
}

#[test]
fn only_a_known_mode_is_on() {
    let r = rig();
    for on in ["lan", "vpn", "public"] {
        r.mode(json!(on));
        assert!(r.remote.is_on(), "{on}");
    }
    for off in [json!("off"), json!("LAN"), json!(""), json!(true), Value::Null] {
        r.mode(off.clone());
        assert!(!r.remote.is_on(), "{off}");
    }
    r.settings.write().unwrap().extra.remove("remote");
    assert!(!r.remote.is_on(), "no section");
}

/// remote.md sections 3.1 and 4: settings the Gateway does not start with let nobody in, and the daemon says why in the Gateway's words.
#[test]
fn settings_that_are_wrong_are_off_with_the_sentence_of_the_gateway() {
    let r = rig();
    let key = r.issue();
    let headers = axum::http::HeaderMap::from_iter([(axum::http::header::AUTHORIZATION, format!("Bearer {key}").parse().unwrap())]);
    assert_eq!(r.remote.authenticate_gateway(&headers), Ok(()));
    for (section, status) in [
        (json!({"mode": "lan"}), 11),
        (json!({"mode": "lan", "address": "desk.home"}), 12),
        (json!({"mode": "lan", "address": "0.0.0.0"}), 13),
        (json!({"mode": "lan", "address": "8.8.8.8"}), 16),
        (json!({"mode": "public", "address": "8.8.8.8"}), 18),
        (json!({"mode": "lan", "address": "192.168.1.5", "port": 7878}), 19),
        (json!({"mode": "lan", "address": "192.168.1.5", "port": 80}), 10),
        (json!({"mode": "lan", "address": "192.168.1.5", "port": "7443"}), 10),
        (json!({"mode": "lan", "address": "192.168.1.5", "alowedDevices": []}), 10),
        (json!(["lan"]), 10),
        (json!("lan"), 10),
        (Value::Null, 10),
    ] {
        r.section(section.clone());
        r.remote.after_settings();
        assert!(!r.remote.is_on(), "{section}");
        assert_eq!(r.remote.authenticate_gateway(&headers), Err(door::Refusal::Off), "{section}");
        let said = r.remote.listens().unwrap_err();
        let gateways = RemoteSection::from_settings(json!({"remote": section}).to_string().as_bytes()).and_then(|s| check(&s, Around::of_this_process())).unwrap_err();
        assert_eq!((said.status(), said.to_string()), (status, gateways.to_string()), "{section}");
    }
}

#[test]
fn a_gateway_key_is_taken_out_of_every_text() {
    let key = format!("gk_{}", "ab12".repeat(16));
    assert_eq!(key::redact(&format!("a {key} b {key}")), "a <redacted: KAgent Gateway key> b <redacted: KAgent Gateway key>");
    for same in ["", "gk_", "a gk_short and gk_ž more", "no key"] {
        assert_eq!(key::redact(same), same);
    }
}
