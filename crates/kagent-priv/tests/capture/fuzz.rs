//! Hostile frames against the capture without a panic: a fixed xorshift generator, no dependency (moved from capture.rs).

use super::dns::query;
use super::*;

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
