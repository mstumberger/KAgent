use super::*;

const AROUND: Around = Around { under_kagent_home: false, daemon_port: 7878 };

fn at(list: &[(&str, &str)]) -> Vec<Address> {
    list.iter().map(|(i, a)| Address { interface: i.to_string(), address: a.parse().unwrap() }).collect()
}

fn routes(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn shown(all: &[Candidate]) -> Vec<(String, String, Kind, bool)> {
    all.iter().map(|c| (c.interface.clone(), c.address.to_string(), c.kind, c.preferred)).collect()
}

fn line(i: &str, a: &str, kind: Kind, preferred: bool) -> (String, String, Kind, bool) {
    (i.into(), a.into(), kind, preferred)
}

/// The shape of `ip -br addr` on a machine with one LAN card and many containers.
fn many_bridges() -> Vec<Address> {
    let mut list = at(&[
        ("lo", "127.0.0.1"),
        ("lo", "::1"),
        ("enp5s0", "192.168.0.45"),
        ("enp5s0", "fe80::1c2d:3e4f:5a6b:7c8d"),
        ("lxcbr0", "10.0.3.1"),
        ("lxcbr0", "fc42:5009:ba4b:5ab0::1"),
        ("virbr0", "192.168.122.1"),
        ("docker0", "192.168.99.1"),
        ("veth5837e68", "fe80::2"),
        ("veth2329029", "10.9.9.9"),
    ]);
    list.extend((1..=16).map(|n| Address { interface: format!("br-{n:012x}"), address: format!("192.168.99.{}", n * 8 + 1).parse().unwrap() }));
    list
}

#[test]
fn one_card_among_many_bridges_is_the_one_suggestion() {
    let all = candidates(&many_bridges(), &routes(&["enp5s0"]), AROUND);
    assert_eq!(shown(&all), [line("enp5s0", "192.168.0.45", Kind::Lan, true)]);
    assert_eq!(all[0].modes, [Mode::Lan, Mode::Vpn, Mode::Public]);
}

#[test]
fn a_wireguard_interface_is_the_vpn_suggestion() {
    let list = at(&[("enp5s0", "192.168.0.45"), ("wg0", "10.8.0.2"), ("wg0", "fd00:8::2")]);
    let all = candidates(&list, &routes(&["enp5s0"]), AROUND);
    assert_eq!(shown(&all), [line("enp5s0", "192.168.0.45", Kind::Lan, true), line("wg0", "10.8.0.2", Kind::Vpn, true), line("wg0", "fd00:8::2", Kind::Vpn, false)]);
}

#[test]
fn a_carrier_shared_address_is_vpn_and_lan_does_not_take_it() {
    let all = candidates(&at(&[("tailscale0", "100.101.102.103"), ("ppp0", "100.64.1.2")]), &[], AROUND);
    assert_eq!(all.iter().map(|c| c.kind).collect::<Vec<_>>(), [Kind::Vpn, Kind::Vpn]);
    assert!(all.iter().all(|c| !c.preferred && c.modes == [Mode::Vpn, Mode::Public]), "two VPN interfaces: none is chosen");
}

#[test]
fn of_two_lan_cards_the_default_routes_is_chosen_and_without_one_none() {
    let list = at(&[("enp5s0", "192.168.0.45"), ("wlp6s0", "192.168.1.20")]);
    let preferred = |r: &[&str]| candidates(&list, &routes(r), AROUND).into_iter().filter(|c| c.preferred).map(|c| c.interface).collect::<Vec<_>>();
    assert_eq!(preferred(&["wlp6s0", "enp5s0"]), ["wlp6s0"]);
    assert_eq!(preferred(&["enp5s0"]), ["enp5s0"]);
    assert_eq!(preferred(&["tun0", "enp5s0"]), ["enp5s0"], "a default route through a VPN does not make it the local network");
    assert!(preferred(&[]).is_empty());
    assert_eq!(candidates(&list, &[], AROUND).len(), 2);
}

#[test]
fn a_machine_with_no_network_gets_no_suggestion() {
    assert!(candidates(&at(&[("lo", "127.0.0.1"), ("docker0", "172.17.0.1"), ("enp5s0", "169.254.7.7"), ("enp5s0", "fe80::1")]), &[], AROUND).is_empty());
    assert!(candidates(&[], &[], AROUND).is_empty());
}

#[test]
fn every_suggestion_passes_the_check_of_each_mode_it_is_offered_for() {
    let mut list = many_bridges();
    list.extend(at(&[("wg0", "10.8.0.2"), ("tailscale0", "100.101.102.103"), ("eth1", "203.0.113.9"), ("eth1", "2001:db8::10"), ("eth2", "fd12::5"), ("eth3", "0.0.0.0"), ("eth3", "224.0.0.1")]));
    for around in [AROUND, Around { under_kagent_home: true, daemon_port: 7878 }] {
        let all = candidates(&list, &routes(&["enp5s0"]), around);
        assert!(all.iter().any(|c| c.kind == Kind::Other && !c.preferred && c.modes == [Mode::Public]), "a public address is for mode public only");
        for c in &all {
            assert!(!c.modes.is_empty() && !c.address.is_loopback() && !c.address.is_unspecified(), "{c:?}");
            for mode in [Mode::Lan, Mode::Vpn, Mode::Public] {
                let section = RemoteSection { mode, address: c.address.to_string(), public_acknowledgement: ACKNOWLEDGEMENT.into(), ..Default::default() };
                assert_eq!(check(&section, around).is_ok(), c.modes.contains(&mode), "{c:?} {mode}");
            }
        }
    }
}

#[test]
fn the_json_names_of_a_candidate() {
    let all = candidates(&at(&[("enp5s0", "192.168.0.45")]), &routes(&["enp5s0"]), AROUND);
    let want = serde_json::json!([{"address": "192.168.0.45", "interface": "enp5s0", "kind": "lan", "preferred": true, "modes": ["lan", "vpn", "public"]}]);
    assert_eq!(serde_json::to_value(all).unwrap(), want);
}
