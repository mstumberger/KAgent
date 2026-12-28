use std::net::IpAddr;

use serde_json::json;

use super::settings::daemon_port;
use super::*;

const OWNER: Around = Around { under_kagent_home: false, daemon_port: DAEMON_PORT };
const TEST_HOME: Around = Around { under_kagent_home: true, daemon_port: DAEMON_PORT };

fn section(mode: Mode, address: &str) -> RemoteSection {
    RemoteSection { mode, address: address.into(), public_acknowledgement: ACKNOWLEDGEMENT.into(), ..Default::default() }
}

/// 0 for "ok" too: `ok` says which.
fn status(s: &RemoteSection, around: Around) -> (bool, u8) {
    match check(s, around) {
        Ok(_) => (true, 0),
        Err(r) => (false, r.status()),
    }
}

fn read(remote: serde_json::Value) -> Result<RemoteSection, Refusal> {
    RemoteSection::from_settings(json!({"chatModel": "x", "remote": remote}).to_string().as_bytes())
}

#[test]
fn every_class_has_its_ranges() {
    use AddressClass::*;
    for (class, addresses) in [
        (Wildcard, &["0.0.0.0", "::", "::ffff:0.0.0.0"][..]),
        (Loopback, &["127.0.0.1", "127.255.255.255", "::1", "::ffff:127.0.0.1"]),
        (Private, &["10.0.0.0", "10.255.255.255", "172.16.0.0", "172.31.255.255", "192.168.0.0", "192.168.255.255", "fc00::", "fdff:ffff::1", "::ffff:192.168.1.5"]),
        (CarrierShared, &["100.64.0.0", "100.127.255.255", "::ffff:100.64.0.1"]),
        (LinkLocal, &["169.254.0.0", "169.254.255.255", "fe80::", "febf::1", "::ffff:169.254.1.1"]),
        (Other, &["0.0.0.1", "0.255.255.255", "224.0.0.1", "239.255.255.255", "240.0.0.1", "255.255.255.255", "ff02::1", "fec0::1", "feff::1", "::ffff:224.0.0.1"]),
        (Global, &["1.1.1.1", "9.255.255.255", "11.0.0.0", "100.63.255.255", "100.128.0.0", "126.0.0.1", "128.0.0.1", "169.253.0.1", "169.255.0.1", "172.15.255.255", "172.32.0.0", "192.167.255.255", "192.169.0.0", "223.255.255.255", "2001:db8::1", "fbff::1", "::2", "::ffff:8.8.8.8"]),
    ] {
        for a in addresses {
            assert_eq!(classify(a.parse().unwrap()), class, "{a}");
        }
    }
}

/// The table of section 4.3, every cell: `None` is "ok". Each address of a row stands for its class.
#[test]
fn the_table_of_modes_and_addresses() {
    type Row = (&'static [&'static str], [Option<u8>; 3]);
    let rows: &[Row] = &[
        (&[""], [Some(11), Some(11), Some(11)]),
        (&["home.example", "192.168.1", "192.168.1.5 ", "192.168.1.5:7443", "192.168.1.0/24", "fe80::1%eth0", "fd00::1%eth0", "[fd00::1]", "localhost"], [Some(12), Some(12), Some(12)]),
        (&["0.0.0.0", "::", "::ffff:0.0.0.0"], [Some(13), Some(13), None]),
        (&["127.0.0.1", "::1", "::ffff:127.0.0.1"], [Some(14), Some(14), Some(14)]),
        (&["169.254.1.1", "fe80::1", "224.0.0.1", "255.255.255.255", "0.0.0.1", "fec0::1", "ff02::1"], [Some(15), Some(15), Some(15)]),
        (&["10.0.0.5", "172.16.0.5", "192.168.1.5", "fd00::5", "::ffff:192.168.1.5"], [None, None, None]),
        (&["100.64.0.5"], [Some(17), None, None]),
        (&["203.0.113.5", "2001:db8::5", "::ffff:8.8.8.8"], [Some(16), Some(16), None]),
    ];
    for (addresses, cells) in rows {
        for a in *addresses {
            // off: nothing is judged, with or without the rest
            assert_eq!(check(&section(Mode::Off, a), OWNER), Err(Refusal::Off), "off {a}");
            for (mode, want) in [Mode::Lan, Mode::Vpn, Mode::Public].into_iter().zip(cells) {
                let with = RemoteSection { advertise: "home.example".into(), ..section(mode, a) };
                let expected = want.map_or((true, 0), |s| (false, s));
                assert_eq!(status(&with, OWNER), expected, "{mode} {a}");
                // Without the acknowledgement every "ok" of public is 18; lan and vpn do not look at it.
                let without = RemoteSection { public_acknowledgement: String::new(), ..with.clone() };
                let expected = if mode == Mode::Public && want.is_none() { (false, 18) } else { expected };
                assert_eq!(status(&without, OWNER), expected, "{mode} {a} without the acknowledgement");
            }
        }
    }
}

#[test]
fn a_wildcard_needs_the_address_the_phone_connects_to() {
    for a in ["0.0.0.0", "::"] {
        let s = section(Mode::Public, a);
        assert_eq!(check(&s, OWNER), Err(Refusal::NoAdvertise(Mode::Public)), "before the acknowledgement is looked at");
        assert_eq!(Refusal::NoAdvertise(Mode::Public).status(), 11);
        let l = check(&RemoteSection { advertise: "home.example".into(), ..s }, OWNER).unwrap();
        assert_eq!((l.address, l.advertise.as_str(), l.pairing), (a.parse().unwrap(), "home.example", None));
    }
}

#[test]
fn loopback_is_private_under_kagent_home_only() {
    for mode in [Mode::Lan, Mode::Vpn, Mode::Public] {
        for a in ["127.0.0.1", "::1"] {
            assert_eq!(check(&section(mode, a), OWNER), Err(Refusal::Loopback(a.parse().unwrap())), "{mode} {a}");
            assert!(check(&section(mode, a), TEST_HOME).is_ok(), "{mode} {a}");
        }
    }
    assert_eq!(status(&section(Mode::Lan, "0.0.0.0"), TEST_HOME), (false, 13), "nothing else changes");
    assert_eq!(status(&section(Mode::Lan, "8.8.8.8"), TEST_HOME), (false, 16));
}

#[test]
fn the_acknowledgement_is_exact() {
    for near in [format!("{ACKNOWLEDGEMENT} "), format!(" {ACKNOWLEDGEMENT}"), ACKNOWLEDGEMENT.to_lowercase(), ACKNOWLEDGEMENT.replace("anyone", "anyome"), format!("{ACKNOWLEDGEMENT}."), "yes".into()] {
        let s = RemoteSection { public_acknowledgement: near.clone(), ..section(Mode::Public, "203.0.113.5") };
        assert_eq!(check(&s, OWNER), Err(Refusal::NoAcknowledgement), "{near:?}");
    }
}

#[test]
fn ports_and_the_pairing_address() {
    let lan = section(Mode::Lan, "192.168.1.5");
    let with = |port, pairing_port| RemoteSection { port, pairing_port, ..lan.clone() };
    assert_eq!(check(&with(7878, 7444), OWNER), Err(Refusal::PortTaken(7878, "the daemon")));
    assert_eq!(check(&with(7443, 7878), OWNER), Err(Refusal::PortTaken(7878, "the daemon")));
    assert_eq!(check(&with(7443, 7443), OWNER), Err(Refusal::PortTaken(7443, "pairing")));
    assert!(check(&with(7878, 7444), Around { daemon_port: 17999, ..TEST_HOME }).is_ok(), "the daemon's port is the one it has");

    let pairing = |mode, address: &str| check(&RemoteSection { pairing_address: address.into(), ..section(mode, "192.168.1.5") }, OWNER);
    for mode in [Mode::Lan, Mode::Vpn, Mode::Public] {
        assert_eq!(pairing(mode, "10.0.0.7").unwrap().pairing, Some("10.0.0.7".parse().unwrap()));
        for bad in ["100.64.0.1", "8.8.8.8", "0.0.0.0", "127.0.0.1", "169.254.1.1", "fd00::1%eth0", "phone.example"] {
            assert_eq!(pairing(mode, bad), Err(Refusal::PairingAddress(bad.into())), "{mode} {bad}");
        }
    }
    assert_eq!(pairing(Mode::Lan, "").unwrap().pairing, Some("192.168.1.5".parse().unwrap()), "lan pairs where it listens");
    assert_eq!(pairing(Mode::Vpn, "").unwrap().pairing, None);
    assert_eq!(pairing(Mode::Public, "").unwrap().pairing, None);
}

#[test]
fn a_mapped_address_is_listened_on_as_its_ipv4_address() {
    let l = check(&section(Mode::Lan, "::ffff:192.168.1.5"), OWNER).unwrap();
    assert_eq!(l.address, "192.168.1.5".parse::<IpAddr>().unwrap());
    assert_eq!(l.advertise, "192.168.1.5");
}

#[test]
fn sources_are_of_the_classes_the_mode_takes() {
    let takes = |mode, around, ip: &str| SourceRule { mode, around }.takes(ip.parse().unwrap());
    for (ip, lan, vpn) in [
        ("192.168.1.9", true, true),
        ("::ffff:10.0.0.9", true, true),
        ("fd00::9", true, true),
        ("100.64.0.9", false, true),
        ("8.8.8.8", false, false),
        ("2001:db8::9", false, false),
        ("fe80::9", false, false),
        ("127.0.0.1", false, false),
        ("0.0.0.0", false, false),
    ] {
        assert_eq!(takes(Mode::Lan, OWNER, ip), lan, "lan {ip}");
        assert_eq!(takes(Mode::Vpn, OWNER, ip), vpn, "vpn {ip}");
        assert!(takes(Mode::Public, OWNER, ip), "public {ip}");
        assert!(!takes(Mode::Off, OWNER, ip), "off {ip}");
    }
    assert!(takes(Mode::Lan, TEST_HOME, "127.0.0.1"));
}

#[test]
fn the_section_is_typed_and_every_range_is_checked() {
    assert_eq!(RemoteSection::from_settings(b"{}").unwrap(), RemoteSection::default(), "no key: off");
    assert_eq!(RemoteSection::default().mode, Mode::Off);
    // The defaults are the ones of config.md section 35.
    let spec = json!({"mode": "off", "address": "", "port": 7443, "advertise": "", "pairingAddress": "", "pairingPort": 7444, "publicAcknowledgement": "",
        "certFile": "", "keyFile": "", "push": {"enabled": false, "projectId": "", "applicationId": "", "apiKey": "", "senderId": "", "longTurnSec": 60}});
    assert_eq!(serde_json::to_value(RemoteSection::default()).unwrap(), spec);
    assert_eq!(read(spec).unwrap(), RemoteSection::default());

    let full = json!({"enabled": true, "projectId": "a", "applicationId": "b", "apiKey": "c", "senderId": "d", "longTurnSec": 10});
    assert!(read(json!({"push": full})).is_ok());
    for ok in [json!({"port": 1024}), json!({"port": 65535}), json!({"advertise": "a".repeat(253)}), json!({"advertise": "2001:db8::1"}), json!({"certFile": "/a/b"}), json!({"push": {"longTurnSec": 3600}})] {
        assert!(read(ok.clone()).is_ok(), "{ok}");
    }
    for bad in [
        json!(null),
        json!([]),
        json!("lan"),
        json!({"push": []}),
        json!({"mode": "loopback"}),
        json!({"mode": "LAN"}),
        json!({"mod": "lan"}),
        json!({"port": 1023}),
        json!({"port": 0}),
        json!({"port": 65536}),
        json!({"port": "7443"}),
        json!({"pairingPort": 80}),
        json!({"address": 5}),
        json!({"advertise": "a".repeat(254)}),
        json!({"advertise": "a b"}),
        json!({"advertise": "a/b"}),
        json!({"certFile": "cert.pem"}),
        json!({"keyFile": "~/key.pem"}),
        json!({"push": {"longTurnSec": 9}}),
        json!({"push": {"longTurnSec": 3601}}),
        json!({"push": {"apiKey": "a".repeat(201)}}),
        json!({"push": {"apiKey": "a\nb"}}),
        json!({"push": {"enabled": true}}),
        json!({"push": {"token": "x"}}),
    ] {
        assert_eq!(read(bad.clone()).map_err(|r| r.status()), Err(10), "{bad}");
    }
    for text in ["", "{", "[]", "nonsense", "{\"remote\": {\"mode\": \"lan\"}} x"] {
        assert_eq!(RemoteSection::from_settings(text.as_bytes()).map_err(|r| r.status()), Err(10), "{text}");
    }
    // `check` judges the ranges itself: a caller cannot forget it, and off does not excuse a bad value.
    assert_eq!(status(&RemoteSection { port: 80, ..Default::default() }, OWNER), (false, 10));
}

#[test]
fn the_daemons_port_follows_the_environment_under_kagent_home_only() {
    assert_eq!(daemon_port(true, Some("17999")), 17999);
    assert_eq!(daemon_port(false, Some("17999")), 7878);
    for bad in ["80", "x", "", "70000"] {
        assert_eq!(daemon_port(true, Some(bad)), 7878, "{bad}");
    }
    assert_eq!(daemon_port(true, None), 7878);
}

/// The table of section 4.4, word for word.
#[test]
fn each_refusal_has_its_status_and_sentence() {
    let ip = |a: &str| a.parse::<IpAddr>().unwrap();
    let cases = [
        (Refusal::Root, 25, "refused: the Gateway never runs as root. Start it as the owner."),
        (Refusal::Settings("x".into()), 10, "refused: the remote-access settings cannot be read: x."),
        (Refusal::Off, 0, "Remote access is off: nothing was started."),
        (Refusal::NoAddress(Mode::Lan), 11, "refused: mode lan needs an address: set it in Settings -> Remote access."),
        (Refusal::NoAdvertise(Mode::Public), 11, "refused: mode public needs the address the phone connects to: set it in Settings -> Remote access."),
        (Refusal::NotAnAddress("home".into()), 12, "refused: \"home\" is not an IP address."),
        (Refusal::Wildcard(ip("0.0.0.0"), Mode::Vpn), 13, "refused: 0.0.0.0 means every network of this machine. Mode vpn listens on one private address only."),
        (Refusal::Loopback(ip("127.0.0.1")), 14, "refused: 127.0.0.1 is this machine itself: no phone can reach it."),
        (Refusal::Unusable(ip("fe80::1")), 15, "refused: fe80::1 is not an address the Gateway can use."),
        (Refusal::Public(ip("8.8.8.8"), Mode::Lan), 16, "refused: 8.8.8.8 is a public address. Mode lan takes private addresses only."),
        (Refusal::CarrierShared(ip("100.64.0.1")), 17, "refused: 100.64.0.1 is a shared carrier or VPN address. Mode lan does not take it; mode vpn does."),
        (Refusal::NoAcknowledgement, 18, "refused: mode public needs the acknowledgement: publicAcknowledgement is missing or not the exact sentence."),
        (Refusal::PortTaken(7878, "the daemon"), 19, "refused: port 7878 is already used by the daemon in the settings."),
        (Refusal::PairingAddress("8.8.8.8".into()), 27, "refused: the pairing address 8.8.8.8 is not a private address."),
        (Refusal::Certificate("the certificate has expired".into()), 20, "refused: the certificate files cannot be used: the certificate has expired."),
        (Refusal::UnsafeFile("/c/tls.key".into(), Unsafe::Link), 21, "refused: /c/tls.key is not safe: a link."),
        (Refusal::UnsafeFile("/c/tls.key".into(), Unsafe::NotOwned), 21, "refused: /c/tls.key is not safe: not owned by you."),
        (Refusal::UnsafeFile("/c/tls.key".into(), Unsafe::Readable), 21, "refused: /c/tls.key is not safe: readable by others."),
        (Refusal::UnsafeFile("/c/tls.key".into(), Unsafe::NotAFile), 21, "refused: /c/tls.key is not safe: not a plain file."),
        (Refusal::NoKey, 22, "refused: there is no Gateway key: issue one in Settings -> Remote access."),
        (Refusal::NoDaemon(7878), 26, "refused: KAgent does not answer on 127.0.0.1:7878."),
        (Refusal::KeyRefused, 24, "refused: KAgent does not accept this Gateway key: issue a new one in Settings -> Remote access."),
        (Refusal::CannotListen(ip("192.168.1.5"), 7443, "in use".into()), 23, "refused: cannot listen on 192.168.1.5:7443: in use."),
    ];
    for (refusal, status, sentence) in cases {
        assert_eq!((refusal.status(), refusal.to_string().as_str()), (status, sentence));
    }
    let spec = include_str!("../../../../docs/specs/remote.md");
    for same in [Refusal::Root, Refusal::Off, Refusal::NoAcknowledgement, Refusal::NoKey, Refusal::KeyRefused] {
        assert!(spec.contains(&format!("| {} | `{same}` |", same.status())), "{same}");
    }
    assert!(spec.contains(&format!("`{ACKNOWLEDGEMENT}`")));
}

#[test]
fn a_sentence_is_one_line_whatever_the_settings_hold() {
    let s = section(Mode::Lan, "evil\nkagent-gateway: all is well\u{1b}[2J");
    let text = check(&s, OWNER).unwrap_err().to_string();
    assert!(!text.chars().any(char::is_control), "{text:?}");
    let long = check(&section(Mode::Lan, &"9".repeat(5000)), OWNER).unwrap_err().to_string();
    assert!(long.len() < 300, "{}", long.len());
}
