//! `net_capture` without root (priv-ops.md section 9): every bad field refused before anything is opened, the exact interface check,
//! host and outgoing frames only, the record limit, the end at its own time, hostile frames without a panic, and no payload byte in
//! the answer. The socket is a fake behind the `System` trait; the frames are built in memory from the RFC layouts (from documentation,
//! not recorded).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kagent_priv::capture::{Dir, Frames, Got, Kind, Tally, MAX_RECORDS};
use kagent_priv::ops::handle;
use kagent_priv::system::{RunOutput, System};
use serde_json::{json, Value};

const MARK: &[u8] = b"PAYLOAD-SECRET-7f3a";

#[derive(Clone)]
enum Feed {
    /// These frames once, then nothing (the wait is slept).
    Once(Vec<(u16, Dir, Vec<u8>)>),
    /// The same frame at once, forever.
    Flood(u16, Dir, Vec<u8>),
    /// Nothing at once, forever (a wait that is not slept).
    Busy,
    /// A read error each time.
    Broken,
}

struct Src {
    feed: Feed,
    at: usize,
}

impl Frames for Src {
    fn next(&mut self, buf: &mut [u8], wait: Duration) -> Got {
        assert!(wait <= Duration::from_millis(200), "the end is checked at least every 200 ms: {wait:?}");
        match &self.feed {
            Feed::Once(list) => match list.get(self.at) {
                Some((proto, dir, bytes)) => {
                    self.at += 1;
                    let n = bytes.len().min(buf.len());
                    buf[..n].copy_from_slice(&bytes[..n]);
                    Got::Frame { len: n, proto: *proto, dir: *dir }
                }
                None => {
                    std::thread::sleep(wait);
                    Got::Idle
                }
            },
            Feed::Flood(proto, dir, bytes) => {
                buf[..bytes.len()].copy_from_slice(bytes);
                Got::Frame { len: bytes.len(), proto: *proto, dir: *dir }
            }
            Feed::Busy => Got::Idle,
            Feed::Broken => Got::Error("Network is down".into()),
        }
    }
}

struct Fake {
    ifaces: Vec<String>,
    feed: Feed,
    opened: Arc<Mutex<Vec<String>>>,
    alarm: Option<u64>,
    /// The files of `/proc` and `/sys` the capture reads (the forwarding switches, an interface's type).
    files: HashMap<String, String>,
}

impl Fake {
    fn new(feed: Feed) -> Self {
        Self { ifaces: vec!["lo".into(), "eth0".into(), "wlp3s0".into()], feed, opened: Default::default(), alarm: None, files: HashMap::new() }
    }
}

impl System for Fake {
    fn read(&self, p: &Path) -> Option<String> {
        self.files.get(p.to_str()?).cloned()
    }
    fn exists(&self, _p: &Path) -> bool {
        // A request that tried to reach a path would find everything here: only the listed names count.
        true
    }
    fn canonicalize(&self, p: &Path) -> Option<PathBuf> {
        Some(p.to_path_buf())
    }
    fn is_symlink(&self, _p: &Path) -> bool {
        false
    }
    fn write(&mut self, p: &Path, _c: &str, _m: u32) -> std::io::Result<()> {
        panic!("net_capture writes no file: {}", p.display())
    }
    fn remove(&mut self, p: &Path) -> std::io::Result<()> {
        panic!("net_capture removes no file: {}", p.display())
    }
    fn run(&mut self, argv: &[String], _t: Duration) -> RunOutput {
        panic!("net_capture runs no program: {argv:?}")
    }
    fn kill(&mut self, _pid: i32, _s: &str) -> Result<(), String> {
        panic!("net_capture signals nothing")
    }
    fn caller_home(&self) -> Option<PathBuf> {
        None
    }
    fn now_stamp(&self) -> String {
        "0".into()
    }
    fn net_ifaces(&self) -> Option<Vec<String>> {
        Some(self.ifaces.clone())
    }
    fn open_capture(&mut self, iface: &str) -> Result<Box<dyn Frames>, String> {
        self.opened.lock().unwrap().push(iface.to_string());
        Ok(Box::new(Src { feed: self.feed.clone(), at: 0 }))
    }
    fn alarm(&mut self, seconds: u64) {
        self.alarm = Some(seconds);
    }
}

fn go(sys: &mut Fake, req: Value) -> Value {
    serde_json::to_value(handle(&req.to_string(), sys)).unwrap()
}

// --- frames, from the RFC layouts (from documentation, not recorded)

fn ipv4(src: [u8; 4], dst: [u8; 4], proto: u8, l4: &[u8]) -> Vec<u8> {
    let total = 20 + l4.len();
    let mut p = vec![0x45, 0, (total >> 8) as u8, total as u8, 0, 0, 0x40, 0, 64, proto, 0, 0];
    p.extend_from_slice(&src);
    p.extend_from_slice(&dst);
    p.extend_from_slice(l4);
    p
}

fn ipv6(src: [u8; 16], dst: [u8; 16], nh: u8, l4: &[u8]) -> Vec<u8> {
    let mut p = vec![0x60, 0, 0, 0, (l4.len() >> 8) as u8, l4.len() as u8, nh, 64];
    p.extend_from_slice(&src);
    p.extend_from_slice(&dst);
    p.extend_from_slice(l4);
    p
}

fn udp(sport: u16, dport: u16, payload: &[u8]) -> Vec<u8> {
    let len = 8 + payload.len();
    let mut u = sport.to_be_bytes().to_vec();
    u.extend_from_slice(&dport.to_be_bytes());
    u.extend_from_slice(&[(len >> 8) as u8, len as u8, 0, 0]);
    u.extend_from_slice(payload);
    u
}

fn tcp(sport: u16, dport: u16, payload: &[u8]) -> Vec<u8> {
    let mut t = sport.to_be_bytes().to_vec();
    t.extend_from_slice(&dport.to_be_bytes());
    t.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0x50, 0x18, 0xff, 0xff, 0, 0, 0, 0]);
    t.extend_from_slice(payload);
    t
}

/// A DNS message for `name` of `qtype`; `reply` sets QR. An answer section with the marker follows the question.
fn dns(name: &str, qtype: u16, reply: bool) -> Vec<u8> {
    let mut d = vec![0x12, 0x34, if reply { 0x81 } else { 0x01 }, 0x00, 0, 1, 0, 1, 0, 0, 0, 0];
    for l in name.split('.').filter(|l| !l.is_empty()) {
        d.push(l.len() as u8);
        d.extend_from_slice(l.as_bytes());
    }
    d.extend_from_slice(&[0]);
    d.extend_from_slice(&qtype.to_be_bytes());
    d.extend_from_slice(&[0, 1, 0xc0, 12, 0, 16, 0, 1, 0, 0, 0, 60, 0, MARK.len() as u8]);
    d.extend_from_slice(MARK);
    d
}

const PC: [u8; 4] = [192, 168, 88, 10];
const RESOLVER: [u8; 4] = [192, 168, 88, 1];
const FAR: [u8; 4] = [203, 0, 113, 9];

fn query(name: &str, qtype: u16) -> (u16, Dir, Vec<u8>) {
    (0x0800, Dir::Out, ipv4(PC, RESOLVER, 17, &udp(40000, 53, &dns(name, qtype, false))))
}

#[test]
fn every_bad_field_is_refused_before_anything_is_opened() {
    let bad = [
        json!({"op": "net_capture", "iface": "eth0", "seconds": 5, "kind": "dns", "filter": "port 53"}),
        json!({"op": "net_capture", "iface": "eth0", "seconds": "5", "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth0", "seconds": 5.5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth0", "seconds": -1, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth0", "seconds": 0, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth0", "seconds": 31, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth0", "seconds": 18446744073709551615u64, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth0", "seconds": 5, "kind": "all"}),
        json!({"op": "net_capture", "iface": "eth0", "seconds": 5, "kind": "DNS"}),
        json!({"op": "net_capture", "iface": "eth0", "seconds": 5}),
        json!({"op": "net_capture", "iface": "eth0", "kind": "dns"}),
        json!({"op": "net_capture", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": null, "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": ["eth0"], "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth9", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "ETH0", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth0 ", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth0/../lo", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "../eth0", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "..", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": ".", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "abcdefghijklmnop", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth0\n", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth\u{0}0", "seconds": 5, "kind": "dns"}),
        json!({"op": "net_capture", "iface": "eth0", "seconds": 5, "kind": "dns", "promisc": true}),
    ];
    for req in bad {
        let mut sys = Fake::new(Feed::Busy);
        let r = go(&mut sys, req.clone());
        assert_eq!(r["ok"], false, "{req}: {r}");
        assert_eq!(r["code"], "invalid_input", "{req}: {r}");
        assert!(sys.opened.lock().unwrap().is_empty() && sys.alarm.is_none(), "{req}: nothing is opened");
    }
    // A dry run validates and opens nothing.
    let mut sys = Fake::new(Feed::Busy);
    let r = go(&mut sys, json!({"op": "net_capture", "iface": "wlp3s0", "seconds": 30, "kind": "conns", "dryRun": true}));
    assert_eq!(r["ok"], true, "{r}");
    assert!(sys.opened.lock().unwrap().is_empty() && r.get("capture").is_none());
    // Interfaces that cannot be listed: refused, nothing opened.
    let mut sys = Fake::new(Feed::Busy);
    sys.ifaces.clear();
    assert_eq!(go(&mut sys, json!({"op": "net_capture", "iface": "eth0", "seconds": 1, "kind": "dns"}))["code"], "invalid_input");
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

fn no_payload(text: &str) {
    let mark = std::str::from_utf8(MARK).unwrap();
    let hex: String = MARK.iter().map(|b| format!("{b:02x}")).collect();
    assert!(!text.contains(mark) && !text.to_lowercase().contains(&hex) && !text.contains("7f3a"), "a payload byte in the answer: {text}");
}

#[test]
fn connections_from_this_pc_side_with_bytes_and_no_payload() {
    let out = ipv4(PC, FAR, 6, &tcp(43210, 443, MARK));
    let back = ipv4(FAR, PC, 6, &tcp(443, 43210, &[MARK, MARK].concat()));
    let frames = vec![
        (0x0800, Dir::Out, out.clone()),
        (0x0800, Dir::In, back.clone()),
        (0x0800, Dir::In, back.clone()),
        (0x0800, Dir::Other, ipv4([192, 168, 88, 23], FAR, 6, &tcp(5000, 443, MARK))),
        // ICMP has no ports.
        (0x0800, Dir::Out, ipv4(PC, FAR, 1, &[8, 0, 0, 0, 0, 1, 0, 1])),
        // Not IP at all (ARP): ignored.
        (0x0806, Dir::In, vec![0, 1, 8, 0, 6, 4, 0, 1]),
    ];
    let mut sys = Fake::new(Feed::Once(frames));
    let r = go(&mut sys, json!({"op": "net_capture", "iface": "wlp3s0", "seconds": 1, "kind": "conns"}));
    let recs = r["capture"]["records"].as_array().unwrap().clone();
    assert_eq!(recs.len(), 2, "{recs:?}");
    assert_eq!(recs[0], json!({"proto": 6, "local": "192.168.88.10", "localPort": 43210, "remote": "203.0.113.9", "remotePort": 443,
        "bytesOut": out.len(), "bytesIn": 2 * back.len(), "packetsOut": 1, "packetsIn": 2}));
    assert_eq!(recs[1]["proto"], 1);
    assert_eq!((recs[1]["localPort"].as_u64(), recs[1]["remotePort"].as_u64()), (Some(0), Some(0)));
    assert_eq!(r["capture"]["skipped"], 1);
    no_payload(&r.to_string());
}

#[test]
fn at_most_5000_records() {
    let mut t = Tally::default();
    for i in 0..6000u32 {
        let dst = [10, (i >> 16) as u8, (i >> 8) as u8, i as u8];
        t.add(Kind::Conns, 0x0800, Dir::Out, &ipv4(PC, dst, 17, &udp(40000, 9, b"")));
        t.add(Kind::Dns, 0x0800, Dir::Out, &ipv4(PC, RESOLVER, 17, &udp(40000, 53, &dns(&format!("h{i}.example"), 1, false))));
    }
    assert_eq!(t.records().len(), MAX_RECORDS);
    assert_eq!(t.dropped, 12000 - MAX_RECORDS as u64);
    // A record already kept still counts.
    let before = t.records().iter().map(|r| r["packetsOut"].as_u64().unwrap_or(0)).sum::<u64>();
    t.add(Kind::Conns, 0x0800, Dir::Out, &ipv4(PC, [10, 0, 0, 0], 17, &udp(40000, 9, b"")));
    assert_eq!(t.records().iter().map(|r| r["packetsOut"].as_u64().unwrap_or(0)).sum::<u64>(), before + 1);
}

fn timed(feed: Feed, seconds: u64) -> (Value, Duration) {
    let mut sys = Fake::new(feed);
    let start = Instant::now();
    let r = go(&mut sys, json!({"op": "net_capture", "iface": "lo", "seconds": seconds, "kind": "conns"}));
    (r, start.elapsed())
}

#[test]
fn the_time_limit_ends_it() {
    let one = Duration::from_secs(1);
    let late = Duration::from_millis(1600);
    let (r, took) = timed(Feed::Flood(0x0800, Dir::Out, ipv4(PC, FAR, 17, &udp(1, 2, b""))), 1);
    assert!(took >= one && took < late, "frames all the time: {took:?}");
    assert!(r["capture"]["frames"].as_u64().unwrap() > 1000, "{}", r["capture"]["frames"]);
    let (_, took) = timed(Feed::Once(vec![]), 1);
    assert!(took >= one && took < late, "no frame at all: {took:?}");
    let (_, took) = timed(Feed::Busy, 1);
    assert!(took >= one && took < late, "a source that never waits: {took:?}");
    let (r, took) = timed(Feed::Broken, 1);
    assert!(took < late, "read errors: {took:?}");
    assert_eq!(r["ok"], true);
    assert!(r["message"].as_str().unwrap().contains("Network is down"), "{r}");
}

/// xorshift64*: the same random frames on every run, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

fn names_are_clean(t: &Tally) {
    for r in t.records() {
        if let Some(n) = r["name"].as_str() {
            assert!(n.len() <= 253 && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.\\".contains(&b)), "{n:?}");
        }
    }
}

#[test]
fn ten_thousand_random_and_every_truncated_frame_without_a_panic() {
    let start = Instant::now();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let valid = [
        query("www.example.com", 1).2,
        ipv4(PC, FAR, 6, &tcp(43210, 443, MARK)),
        ipv6([1; 16], [2; 16], 17, &udp(40000, 53, &dns("x.example", 28, false))),
    ];
    let mut tally = (Tally::default(), Tally::default());
    for i in 0..10_000 {
        let len = (rng.next() % 2048) as usize;
        let mut f = rng.bytes(len);
        // Half of them look like IP at first, so the parser goes deeper than the version check.
        if i % 2 == 0 && !f.is_empty() {
            f[0] = if i % 4 == 0 { 0x45 } else { 0x60 };
            if f.len() > 9 {
                f[9] = 17;
                f[6] = if i % 4 == 0 { 0 } else { 17 };
            }
        }
        let proto = match i % 3 {
            0 => 0x0800,
            1 => 0x86dd,
            _ => rng.next() as u16,
        };
        tally.0.add(Kind::Dns, proto, Dir::Out, &f);
        tally.1.add(Kind::Conns, proto, Dir::In, &f);
    }
    for v in &valid {
        for cut in 0..=v.len() {
            for proto in [0x0800, 0x86dd] {
                tally.0.add(Kind::Dns, proto, Dir::Out, &v[..cut]);
                tally.1.add(Kind::Conns, proto, Dir::Out, &v[..cut]);
            }
        }
        // Each byte of a valid frame changed, one at a time.
        for at in 0..v.len() {
            let mut m = v.clone();
            m[at] = rng.next() as u8;
            tally.0.add(Kind::Dns, 0x0800, Dir::Out, &m);
            tally.0.add(Kind::Dns, 0x86dd, Dir::Out, &m);
        }
    }
    names_are_clean(&tally.0);
    assert!(tally.0.records().len() <= MAX_RECORDS && tally.1.records().len() <= MAX_RECORDS);
    no_payload(&serde_json::to_string(&tally.0.records()).unwrap());
    assert!(start.elapsed() < Duration::from_secs(20), "bounded time: {:?}", start.elapsed());
}

const V4_FORWARD: &str = "/proc/sys/net/ipv4/ip_forward";
const V6_FORWARD: &str = "/proc/sys/net/ipv6/conf/all/forwarding";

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

#[test]
fn on_loopback_each_frame_counts_once_and_each_flow_shows_once() {
    // On `lo` the kernel hands every frame over twice (outgoing, then for the host), and both ends are this PC.
    const LO: [u8; 4] = [127, 0, 0, 1];
    let ask = ipv4(LO, LO, 6, &tcp(40000, 5432, MARK));
    let answer = ipv4(LO, LO, 6, &tcp(5432, 40000, &[MARK, MARK].concat()));
    let frames = vec![
        (0x0800, Dir::Out, ask.clone()),
        (0x0800, Dir::In, ask.clone()),
        (0x0800, Dir::Out, answer.clone()),
        (0x0800, Dir::In, answer.clone()),
    ];
    let mut sys = Fake::new(Feed::Once(frames));
    sys.files.insert("/sys/class/net/lo/type".into(), "772\n".into());
    let r = go(&mut sys, json!({"op": "net_capture", "iface": "lo", "seconds": 1, "kind": "conns"}));
    let c = &r["capture"];
    assert_eq!(c["frames"], 2, "each frame once: {c}");
    let recs = c["records"].as_array().unwrap();
    assert_eq!(recs.len(), 1, "one flow, not two with the ends swapped: {recs:?}");
    let (out, back) = (recs[0]["bytesOut"].as_u64().unwrap(), recs[0]["bytesIn"].as_u64().unwrap());
    assert_eq!((recs[0]["packetsOut"].as_u64(), recs[0]["packetsIn"].as_u64()), (Some(1), Some(1)), "{recs:?}");
    let mut sizes = [out, back];
    sizes.sort();
    assert_eq!(sizes, [ask.len() as u64, answer.len() as u64], "{recs:?}");
    // A DNS question on `lo` (a local resolver) counts once too.
    let q = ipv4(LO, [127, 0, 0, 53], 17, &udp(40000, 53, &dns("once.example", 1, false)));
    let mut sys = Fake::new(Feed::Once(vec![(0x0800, Dir::Out, q.clone()), (0x0800, Dir::In, q)]));
    sys.files.insert("/sys/class/net/lo/type".into(), "772\n".into());
    let r = go(&mut sys, json!({"op": "net_capture", "iface": "lo", "seconds": 1, "kind": "dns"}));
    assert_eq!(r["capture"]["records"][0]["count"], 1, "{r}");
    // Another interface keeps both directions (a host frame there is a real arrival).
    let mut sys = Fake::new(Feed::Once(vec![(0x0800, Dir::Out, ask.clone()), (0x0800, Dir::In, answer.clone())]));
    let r = go(&mut sys, json!({"op": "net_capture", "iface": "eth0", "seconds": 1, "kind": "conns"}));
    assert_eq!(r["capture"]["frames"], 2, "{r}");
}

#[test]
fn the_answer_says_whether_this_pc_forwards() {
    let cases: [(&[(&str, &str)], Value); 5] = [
        (&[(V4_FORWARD, "1\n"), (V6_FORWARD, "0\n")], json!(true)),
        (&[(V4_FORWARD, "0\n"), (V6_FORWARD, "1\n")], json!(true)),
        (&[(V4_FORWARD, "0\n"), (V6_FORWARD, "0\n")], json!(false)),
        (&[(V4_FORWARD, "0\n")], Value::Null),
        (&[], Value::Null),
    ];
    for (files, want) in cases {
        let mut sys = Fake::new(Feed::Once(vec![]));
        for (k, v) in files {
            sys.files.insert(k.to_string(), v.to_string());
        }
        let r = go(&mut sys, json!({"op": "net_capture", "iface": "eth0", "seconds": 1, "kind": "conns"}));
        assert_eq!(r["capture"]["forwards"], want, "{files:?}: {r}");
    }
}
