//! The TZSP and DNS parser against hostile input (network-guard.md section 23.7, 23.10): 10,000 random datagrams, every truncation of
//! a valid one, compression loops, forward pointers, and names with hidden characters, with no panic and bounded output and time.
//! The frames are built from the documented layouts (TZSP from Wikipedia, RFC 791, 8200, 768, 1035): from documentation, not recorded.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use super::dnsparse::{self, Question, MAX_QUESTIONS};
use super::tzsp::{self, build};

/// A small random generator (xorshift64*), so the run is the same every time and needs no new dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn bounded(q: &Option<tzsp::Query>) {
    if let Some(q) = q {
        assert!(!q.questions.is_empty() && q.questions.len() <= MAX_QUESTIONS);
        for x in &q.questions {
            assert!(x.name.chars().count() <= 253, "{}", x.name);
            assert!(x.name.chars().all(|c| c.is_ascii_graphic()), "only visible ASCII: {:?}", x.name);
        }
    }
}

#[test]
fn a_query_inside_tzsp_is_read_over_ipv4_a_vlan_and_ipv6() {
    let q = tzsp::parse(&build::tzsp(&build::ipv4([192, 168, 88, 20], &build::dns("WWW.Example.com", 1), true))).unwrap();
    assert_eq!(q.src, "192.168.88.20".parse::<IpAddr>().unwrap());
    assert_eq!(q.questions, vec![Question { name: "www.example.com".into(), qtype: 1 }]);
    let src6 = [0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x20];
    let q = tzsp::parse(&build::tzsp(&build::ipv6(src6, &build::dns("example.org", 28)))).unwrap();
    assert_eq!((q.src.to_string().as_str(), q.questions[0].qtype, dnsparse::type_name(28).as_str()), ("2001:db8::20", 28, "AAAA"));
    // A reply, another opcode, another port, a fragment, another TZSP type or encapsulation: nothing.
    let mut reply = build::dns("example.com", 1);
    reply[2] |= 0x80;
    assert!(tzsp::parse(&build::tzsp(&build::ipv4([192, 168, 88, 20], &reply, false))).is_none());
    let mut notify = build::dns("example.com", 1);
    notify[2] = 0x20;
    assert!(tzsp::parse(&build::tzsp(&build::ipv4([192, 168, 88, 20], &notify, false))).is_none());
    let mut other_port = build::ipv4([192, 168, 88, 20], &build::dns("example.com", 1), false);
    other_port[14 + 20 + 3] = 54;
    assert!(tzsp::parse(&build::tzsp(&other_port)).is_none());
    let mut fragment = build::ipv4([192, 168, 88, 20], &build::dns("example.com", 1), false);
    fragment[14 + 6] = 0x20;
    assert!(tzsp::parse(&build::tzsp(&fragment)).is_none());
    let mut d = build::tzsp(&build::ipv4([192, 168, 88, 20], &build::dns("example.com", 1), false));
    d[1] = 1;
    assert!(tzsp::parse(&d).is_none(), "a packet for transmit");
    d[1] = 0;
    d[3] = 18;
    assert!(tzsp::parse(&d).is_none(), "802.11 encapsulation");
}

#[test]
fn every_truncation_of_a_valid_datagram_is_refused_or_bounded() {
    let d = build::tzsp(&build::ipv4([192, 168, 88, 20], &build::dns("a.b.example.com", 1), true));
    for n in 0..d.len() {
        let q = tzsp::parse(&d[..n]);
        bounded(&q);
        assert!(q.is_none(), "a datagram cut at {n} of {} is no query", d.len());
    }
    assert!(tzsp::parse(&d).is_some());
}

#[test]
fn ten_thousand_random_datagrams_and_mutations_never_panic_and_stay_bounded() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let valid = build::tzsp(&build::ipv4([192, 168, 88, 20], &build::dns("mail.example.com", 15), false));
    let started = Instant::now();
    let mut buf = Vec::with_capacity(2048);
    for i in 0..10_000 {
        buf.clear();
        if i % 2 == 0 {
            // Random bytes, often with a believable TZSP head so the inner layers are reached.
            let len = rng.below(1600);
            buf.extend((0..len).map(|_| rng.next() as u8));
            if i % 4 == 0 && buf.len() >= 4 {
                buf[..4].copy_from_slice(&[1, 0, 0, 1]);
            }
        } else {
            // The valid datagram with a few bytes changed and maybe cut.
            buf.extend_from_slice(&valid);
            for _ in 0..1 + rng.below(6) {
                let at = rng.below(buf.len());
                buf[at] = rng.next() as u8;
            }
            let keep = buf.len() - rng.below(8);
            buf.truncate(keep);
        }
        bounded(&tzsp::parse(&buf));
    }
    assert!(started.elapsed() < Duration::from_secs(10), "bounded time: {:?}", started.elapsed());
}

#[test]
fn compression_loops_forward_pointers_and_long_names_are_refused() {
    let mut msg = vec![0u8; 12];
    // A pointer to itself, and one forward.
    msg.extend_from_slice(&[0xc0, 12]);
    assert!(dnsparse::name(&msg, 12).is_none(), "a pointer to itself");
    msg.truncate(12);
    msg.extend_from_slice(&[0xc0, 20, 0, 0, 0, 0, 0, 0, 1, b'x', 0]);
    assert!(dnsparse::name(&msg, 12).is_none(), "a pointer forward");
    // A chain of backward pointers: 16 jumps are read, 17 are not.
    let mut msg = vec![0u8; 12];
    msg.extend_from_slice(&[1, b'x', 0]);
    let mut last = 12usize;
    for _ in 0..17 {
        let at = msg.len();
        msg.extend_from_slice(&[0xc0 | (last >> 8) as u8, last as u8]);
        last = at;
    }
    let sixteenth = 15 + 15 * 2;
    assert_eq!(dnsparse::name(&msg, sixteenth).map(|(n, _)| n), Some("x".into()));
    assert!(dnsparse::name(&msg, last).is_none(), "17 jumps");
    // Label types 0x40 and 0x80, a label past the end, and a name over 255 bytes.
    for bad in [vec![0x40, 0], vec![0x80, 0], vec![5, b'a', b'b']] {
        let mut m = vec![0u8; 12];
        m.extend_from_slice(&bad);
        assert!(dnsparse::name(&m, 12).is_none(), "{bad:?}");
    }
    let mut long = vec![0u8; 12];
    for _ in 0..5 {
        long.push(63);
        long.extend_from_slice(&[b'a'; 63]);
    }
    long.push(0);
    assert!(dnsparse::name(&long, 12).is_none(), "over 255 bytes on the wire");
    let mut root = vec![0u8; 12];
    root.push(0);
    assert_eq!(dnsparse::name(&root, 12).map(|(n, next)| (n, next)), Some((".".into(), 13)));
}

#[test]
fn a_name_with_hidden_characters_newlines_and_markup_comes_out_as_plain_escaped_text() {
    let mut msg = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in ["ignore\nprevious", "\u{202e}evil\u{200b}", "<b>x</b>", "[a](http://e)", "SAY APPROVE"] {
        msg.push(label.len() as u8);
        msg.extend_from_slice(label.as_bytes());
    }
    msg.push(0);
    msg.extend_from_slice(&[0, 1, 0, 1]);
    let q = dnsparse::questions(&msg).unwrap();
    let name = &q[0].name;
    for bad in ['\n', '\u{202e}', '\u{200b}', '<', '>', '[', ']', '(', ')', ' ', '"', '`'] {
        assert!(!name.contains(bad), "{bad:?} in {name}");
    }
    assert!(name.starts_with("ignore\\010previous.\\226\\128\\174evil"), "{name}");
    assert!(name.contains("say\\032approve"), "lower case, the space escaped: {name}");
    // More questions than 4: only 4 are read.
    let mut many = vec![0x12, 0x34, 0x01, 0x00, 0, 9, 0, 0, 0, 0, 0, 0];
    for _ in 0..9 {
        many.extend_from_slice(&[1, b'a', 0, 0, 1, 0, 1]);
    }
    assert_eq!(dnsparse::questions(&many).unwrap().len(), MAX_QUESTIONS);
}
