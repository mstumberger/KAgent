use std::os::unix::fs::symlink;

use kagent_core::remote::wire::ToDaemon;
use kagent_core::remote::{Around, Refusal, Unsafe, ACKNOWLEDGEMENT};
use serde_json::json;

use crate::control::{hello, GatewayKey};
use crate::start::{effective_uid, prepare, Place};
use crate::test_rig::{key_text, set_mode, Rig};

fn lan() -> serde_json::Value {
    json!({"mode": "lan", "address": "127.0.0.1"})
}

fn unsafe_file(rig: &Rig, name: &str, why: Unsafe) -> Refusal {
    Refusal::UnsafeFile(rig.gateway().join(name).display().to_string(), why)
}

#[test]
fn root_is_refused_before_anything_is_read() {
    let place = Place { config: "/nonexistent-kagent".into(), around: Around { under_kagent_home: true, daemon_port: 7878 }, uid: 0 };
    assert_eq!(prepare(&place, chrono::Utc::now()).unwrap_err(), Refusal::Root);
    assert_eq!(effective_uid(), kagent_core::sandbox::grants::uid(), "the kernel's answer");
}

#[test]
fn settings_that_cannot_be_read_and_mode_off() {
    let rig = Rig::new(json!({}));
    assert_eq!(rig.prepare().unwrap_err(), Refusal::Off, "off is the default");
    let file = rig.dir.path().join("settings.json");
    std::fs::write(&file, "{\"remote\": ").unwrap();
    assert_eq!(rig.prepare().unwrap_err().status(), 10);
    std::fs::remove_file(&file).unwrap();
    assert_eq!(rig.prepare().unwrap_err(), Refusal::Settings(format!("{}: entity not found", file.display())));
    assert_eq!(rig.names(), ["gateway-key.secret"], "nothing was made");
}

#[test]
fn the_order_of_the_table_holds_when_everything_is_wrong() {
    // Each step repairs the first fault only.
    let rig = Rig::new(json!({"mode": "public", "port": 1, "certFile": "/x"}));
    let mut s = json!({"mode": "public", "port": 17878, "certFile": "/x", "pairingAddress": "8.8.8.8"});
    std::fs::remove_file(rig.gateway().join("gateway-key.secret")).unwrap();
    rig.private("tls.key", "damaged");
    set_mode(&rig.gateway().join("tls.key"), 0o644);
    let mut statuses = vec![rig.prepare().unwrap_err().status()];
    let mut step = |key: &str, value: &str| {
        s[key] = if key == "port" { json!(7443) } else { json!(value) };
        rig.settings(s.clone());
        statuses.push(rig.prepare().unwrap_err().status());
    };
    step("address", "");
    step("address", "x");
    step("address", "10.0.0.1");
    step("publicAcknowledgement", ACKNOWLEDGEMENT);
    step("port", "");
    step("pairingAddress", "");
    step("certFile", "");
    set_mode(&rig.gateway().join("tls.key"), 0o600);
    step("certFile", "");
    std::fs::remove_file(rig.gateway().join("tls.key")).unwrap();
    step("certFile", "");
    assert_eq!(statuses, [10, 11, 12, 18, 19, 27, 20, 21, 20, 22]);
    assert!(rig.names().is_empty(), "a refused start writes nothing");
}

#[test]
fn a_file_that_is_not_safe_is_named() {
    for name in ["tls.key", "tls.crt", "device-ca.key", "device-ca.crt", "gateway-key.secret", "other"] {
        let rig = Rig::new(lan());
        rig.prepare().unwrap();
        rig.private("other", "x");
        let path = rig.gateway().join(name);
        for mode in [0o640, 0o604, 0o620, 0o601] {
            set_mode(&path, mode);
            assert_eq!(rig.prepare().unwrap_err(), unsafe_file(&rig, name, Unsafe::Readable), "{name} {mode:o}");
        }
        set_mode(&path, 0o600);
        rig.prepare().unwrap();
        let away = rig.dir.path().join("away");
        std::fs::rename(&path, &away).unwrap();
        symlink(&away, &path).unwrap();
        assert_eq!(rig.prepare().unwrap_err(), unsafe_file(&rig, name, Unsafe::Link), "{name}");
        std::fs::remove_file(&path).unwrap();
        std::fs::DirBuilder::new().create(&path).unwrap();
        set_mode(&path, 0o700); // not a program: a folder
        if name != "other" {
            assert_eq!(rig.prepare().unwrap_err(), unsafe_file(&rig, name, Unsafe::NotAFile), "{name}");
        }
    }
}

#[test]
fn the_folder_itself_is_judged_too() {
    let rig = Rig::new(lan());
    let folder = |why| Refusal::UnsafeFile(rig.gateway().display().to_string(), why);
    set_mode(&rig.gateway(), 0o750); // not a program: a folder
    assert_eq!(rig.prepare().unwrap_err(), folder(Unsafe::Readable));
    set_mode(&rig.gateway(), 0o700); // not a program: a folder
    let away = rig.dir.path().join("away");
    std::fs::rename(rig.gateway(), &away).unwrap();
    symlink(&away, rig.gateway()).unwrap();
    assert_eq!(rig.prepare().unwrap_err(), folder(Unsafe::Link));
    std::fs::remove_file(rig.gateway()).unwrap();
    assert_eq!(rig.prepare().unwrap_err(), Refusal::NoKey, "no folder: no key was ever issued");
}

#[test]
fn a_file_of_another_user_is_refused() {
    let mut rig = Rig::new(lan());
    rig.place.uid += 1; // the files are ours, the Gateway is somebody else
    assert!(matches!(rig.prepare().unwrap_err(), Refusal::UnsafeFile(_, Unsafe::NotOwned)));
}

#[test]
fn only_a_whole_gateway_key_counts_and_no_text_shows_it() {
    let rig = Rig::new(lan());
    for bad in ["", "\n", "gk_", "gk_0a0a", &key_text().to_uppercase(), &key_text().replace("gk_", "at_"), &format!("{} ", key_text()), &format!("{0}\n{0}", key_text()), &format!("{}0", key_text())] {
        rig.private("gateway-key.secret", bad);
        let r = rig.prepare().unwrap_err();
        assert_eq!(r, Refusal::NoKey, "{bad:?}");
    }
    rig.private("gateway-key.secret", &format!("{}\n", key_text()));
    let ready = rig.prepare().unwrap();
    assert_eq!(ready.key.expose(), key_text());
    assert!(!format!("{ready:?}").contains("0a0a"), "Debug hides the key");
    assert!(GatewayKey::parse(&[0xff, 0xfe]).is_none());
}

#[test]
fn hello_is_the_message_of_the_spec() {
    let ready = Rig::new(json!({"mode": "lan", "address": "::ffff:127.0.0.1", "advertise": "home.example"})).prepare().unwrap();
    let hello = serde_json::to_value(ToDaemon::Hello(hello(&ready.listen, &ready.identity.fingerprint))).unwrap();
    assert_eq!(
        hello,
        json!({"type": "hello", "version": env!("CARGO_PKG_VERSION"), "mode": "lan", "address": "127.0.0.1", "port": 7443, "advertise": "home.example",
            "fingerprint": ready.identity.fingerprint, "pid": std::process::id()})
    );
}
