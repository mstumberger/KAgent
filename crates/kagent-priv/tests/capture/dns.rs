//! The DNS questions of `net_capture` and the one frame builder for them (moved from capture.rs).

use super::*;

pub(super) fn query(name: &str, qtype: u16) -> (u16, Dir, Vec<u8>) {
    (0x0800, Dir::Out, ipv4(PC, RESOLVER, 17, &udp(40000, 53, &dns(name, qtype, false))))
}

#[test]
fn dns_names_of_this_pc_only_and_no_payload() {
    let frames = vec![
        query("www.Example.com", 1),
        query("www.example.com", 1),
        query("www.example.com", 28),
        // A reply (QR 1) is not a question this PC asked.
        (0x0800, Dir::In, ipv4(RESOLVER, PC, 17, &udp(53, 40000, &dns("www.example.com", 1, true)))),
        // Another host's query (a switch that floods, a broadcast): never parsed.
        (0x0800, Dir::Other, ipv4([192, 168, 88, 23], RESOLVER, 17, &udp(40000, 53, &dns("other-host.example", 1, false)))),
        // mDNS is not port 53.
        (0x0800, Dir::Out, ipv4(PC, [224, 0, 0, 251], 17, &udp(5353, 5353, &dns("printer.local", 1, false)))),
        // IPv6, and a name with hostile bytes.
        (0x86dd, Dir::Out, ipv6([0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10], [0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x53], 17, &udp(40001, 53, &dns("a\u{1b}[31m<b>.example", 16, false)))),
    ];
    let mut sys = Fake::new(Feed::Once(frames));
    let r = go(&mut sys, json!({"op": "net_capture", "iface": "eth0", "seconds": 1, "kind": "dns"}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(*sys.opened.lock().unwrap(), ["eth0"]);
    assert_eq!(sys.alarm, Some(6), "an alarm at seconds + 5");
    let c = &r["capture"];
    assert_eq!((c["frames"].as_u64(), c["skipped"].as_u64(), c["dropped"].as_u64()), (Some(7), Some(1), Some(0)), "{c}");
    let recs = c["records"].as_array().unwrap();
    assert_eq!(recs[0], json!({"name": "www.example.com", "qtype": 1, "server": "192.168.88.1", "count": 2}));
    assert!(recs.contains(&json!({"name": "www.example.com", "qtype": 28, "server": "192.168.88.1", "count": 1})));
    assert!(recs.contains(&json!({"name": "a\\027\\09131m\\060b\\062.example", "qtype": 16, "server": "2001:db8::53", "count": 1})), "{recs:?}");
    assert_eq!(recs.len(), 3, "{recs:?}");
    let text = r.to_string();
    assert!(!text.contains("other-host") && !text.contains("printer"), "{text}");
    no_payload(&text);
}

#[test]
fn dns_questions_only_from_frames_this_pc_sends() {
    // This PC answers DNS for others (libvirt, a hotspot): their questions arrive for this host and are not this PC's own.
    let client = [192, 168, 122, 50];
    let frames = vec![
        (0x0800, Dir::In, ipv4(client, PC, 17, &udp(40000, 53, &dns("guest-asks.example", 1, false)))),
        query("pc-asks.example", 1),
    ];
    let mut sys = Fake::new(Feed::Once(frames));
    let r = go(&mut sys, json!({"op": "net_capture", "iface": "eth0", "seconds": 1, "kind": "dns"}));
    let recs = r["capture"]["records"].as_array().unwrap();
    assert_eq!(recs.len(), 1, "{recs:?}");
    assert_eq!(recs[0]["name"], "pc-asks.example");
    assert!(!r.to_string().contains("guest-asks"), "{r}");
}
