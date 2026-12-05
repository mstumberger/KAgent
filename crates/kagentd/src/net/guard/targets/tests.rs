use serde_json::json;

use super::*;

fn p(s: &str) -> Prefix {
    Prefix::parse(s).unwrap()
}

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

#[test]
fn parsing_normalises_and_refuses_anything_but_an_address() {
    assert_eq!(p("203.0.113.77/24").render(), "203.0.113.0/24");
    assert_eq!(p("203.0.113.9/32").render(), "203.0.113.9");
    assert_eq!(p(" 203.0.113.9 ").render(), "203.0.113.9");
    assert_eq!(p("2001:db8::1/128").render(), "2001:db8::1");
    assert_eq!(p("2001:db8:1:2::/48").render(), "2001:db8:1::/48");
    assert_eq!(p("::ffff:203.0.113.9").render(), "203.0.113.9");
    for bad in ["1.2.3.4&list=x", "evil.example", "1.2.3.4/33", "1.2.3.4/", "", "1.2.3.4;/system reset", "1.2.3.4?x", "1.2.3.4/+8", "2001:db8::1/129", "1.2.3.4\u{202e}", "1.2.3 .4"] {
        assert!(Prefix::parse(bad).is_err(), "{bad} must be refused");
    }
}

#[test]
fn wider_than_24_or_48_is_refused() {
    assert!(check_width(&p("203.0.113.0/24")).is_ok());
    assert!(check_width(&p("203.0.113.9")).is_ok());
    assert!(check_width(&p("198.51.0.0/16")).unwrap_err().contains("too wide"));
    assert!(check_width(&p("10.0.0.0/8")).is_err());
    assert!(check_width(&p("0.0.0.0/0")).is_err());
    assert!(check_width(&p("2001:db8::/32")).is_err());
    assert!(check_width(&p("2001:db8::/48")).is_ok());
}

#[test]
fn private_loopback_multicast_and_everything_are_never_blocked() {
    for t in ["10.0.0.0/8", "10.1.2.3", "192.168.88.1", "172.20.0.0/24", "127.0.0.1", "169.254.1.1", "224.0.0.251", "255.255.255.255", "0.0.0.0/0", "100.64.0.1", "fe80::1", "fd00::1", "::1", "ff02::1"] {
        assert!(check_built_in(&p(t)).is_err(), "{t}");
    }
    assert!(check_built_in(&p("203.0.113.9")).is_ok());
    assert!(check_built_in(&p("2001:db8::9")).is_ok());
}

fn facts() -> Facts {
    // From documentation, not recorded: documentation ranges only.
    let (router, gateways, dns) = router_facts(
        &json!([{"address": "192.0.2.1/24", "interface": "bridge"}, {"address": "198.51.100.20/24", "interface": "ether1"}]),
        &json!([{"dst-address": "0.0.0.0/0", "gateway": "198.51.100.1", "immediate-gw": "198.51.100.1%ether1"}, {"dst-address": "192.0.2.0/24", "gateway": "bridge"}]),
        &json!({"servers": "203.0.113.53", "dynamic-servers": "203.0.113.54,2001:db8::53"}),
    );
    Facts { router, gateways, dns, local: vec![ip("192.0.2.10")], resolvers: vec![ip("203.0.113.60")], configured: vec![ip("192.0.2.1"), ip("192.0.2.99")], owner: vec![p("203.0.113.200")] }
}

#[test]
fn router_facts_are_read_from_the_router_answers() {
    let f = facts();
    assert_eq!(f.router, vec![ip("192.0.2.1"), ip("198.51.100.20")]);
    assert_eq!(f.gateways, vec![ip("198.51.100.1"), ip("198.51.100.1")]);
    assert_eq!(f.dns, vec![ip("203.0.113.53"), ip("203.0.113.54"), ip("2001:db8::53")]);
}

#[test]
fn the_router_gateway_dns_this_pc_and_the_owners_list_are_refused_with_a_reason() {
    let f = facts();
    let cases = [
        ("192.0.2.1", "router's own"),
        ("198.51.100.1", "default gateway"),
        ("198.51.100.0/24", "198.51.100"),
        ("203.0.113.53", "DNS server of the router"),
        ("2001:db8::53", "DNS server"),
        ("192.0.2.10", "this PC"),
        ("203.0.113.60", "resolver of this PC"),
        ("192.0.2.99", "honeypot"),
        ("203.0.113.200", "never-block list"),
        ("203.0.113.0/24", "203.0.113"),
    ];
    for (t, why) in cases {
        let e = check_facts(&p(t), &f).unwrap_err();
        assert!(e.contains(why), "{t}: {e}");
    }
    assert!(check_facts(&p("203.0.113.9"), &f).is_ok());
}

#[test]
fn local_files_are_parsed() {
    let trie = "Main:\n  +-- 0.0.0.0/0 3 0 5\n     |-- 0.0.0.0\n        /0 universe UNICAST\n     |-- 192.0.2.10\n        /32 host LOCAL\nLocal:\n     |-- 127.0.0.1\n        /32 host LOCAL\n     |-- 192.0.2.10\n        /32 host LOCAL\n";
    assert_eq!(parse_fib_trie(trie), vec![ip("192.0.2.10"), ip("127.0.0.1")]);
    let v6 = "20010db8000000000000000000000010 02 40 00 80 eth0\nfe800000000000000000000000000001 02 40 20 80 eth0\nshort 1\n";
    assert_eq!(parse_if_inet6(v6), vec![ip("2001:db8::10"), ip("fe80::1")]);
    assert_eq!(parse_resolv("# x\nnameserver 127.0.0.53\nnameserver fe80::1%eth0\noptions edns0\n"), vec![ip("127.0.0.53"), ip("fe80::1")]);
    assert_eq!(host_ip("192.0.2.1:8443"), Some(ip("192.0.2.1")));
    assert_eq!(host_ip("[2001:db8::1]:443"), Some(ip("2001:db8::1")));
    assert_eq!(host_ip("router.lan"), None);
}
