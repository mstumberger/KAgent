//! Failures per source address and the waits they bring (remote.md section 8.4), and the handshakes in progress (8.3). In memory only.
//! Whoever reaches the port chooses the address he comes from, so: a number of failures shuts only its own source out, no source can take
//! every place, and a source a Paired device came from is slowed and never shut out.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use crate::quota::Bucket;

/// Handshakes in progress, all sources.
pub const HANDSHAKES: u32 = 64;
/// Of them, those of one source that no Paired device came from.
pub const OF_A_STRANGER: u32 = 8;
/// Of them, all sources that no Paired device came from.
pub const OF_STRANGERS: u32 = 48;

/// So many failures within `WITHIN` bring the first wait.
const FAILURES: usize = 5;
const WITHIN: Duration = Duration::from_secs(60);
const FIRST_WAIT: Duration = Duration::from_secs(10);
const LONGEST_WAIT: Duration = Duration::from_secs(3600);
/// Without a failure for this long the count is forgotten.
const FORGIVEN: Duration = Duration::from_secs(3600);
/// A source is known for this long after a Paired device was let in from it.
const KNOWN: Duration = Duration::from_secs(24 * 3600);
/// The handshakes a second of a known source that would be shut out.
const SLOWED: u32 = 10;
const MOST_SOURCES: usize = 4096;

#[derive(Default)]
pub struct Waits {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    sources: HashMap<IpAddr, Source>,
    /// Handshakes in progress by source.
    shaking: HashMap<IpAddr, u32>,
    /// Those of strangers.
    strangers: u32,
}

struct Source {
    /// The last failures, at most `FAILURES`.
    failed: Vec<Instant>,
    wait: Option<(Duration, Instant)>,
    let_in: Option<Instant>,
    slow: Bucket,
    /// When it last did something that counts.
    last: Instant,
}

/// A handshake in progress, for as long as this is held.
pub struct Shaking {
    waits: Arc<Waits>,
    source: IpAddr,
    stranger: bool,
}

impl Drop for Shaking {
    fn drop(&mut self) {
        let mut inner = self.waits.inner.lock().unwrap();
        if self.stranger {
            inner.strangers -= 1;
        }
        if let Some(n) = inner.shaking.get_mut(&self.source) {
            *n -= 1;
            if *n == 0 {
                inner.shaking.remove(&self.source);
            }
        }
    }
}

/// One source: an IPv4 address, or the /64 a provider gives to one customer.
fn source(from: IpAddr) -> IpAddr {
    match from.to_canonical() {
        IpAddr::V6(a) => {
            let s = a.segments();
            Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0).into()
        }
        v4 => v4,
    }
}

impl Source {
    fn new(now: Instant) -> Self {
        Self { failed: Vec::new(), wait: None, let_in: None, slow: Bucket::new(SLOWED, SLOWED, now), last: now }
    }

    fn is_known(&self, now: Instant) -> bool {
        self.let_in.is_some_and(|at| now.saturating_duration_since(at) < KNOWN)
    }

    fn forgive(&mut self, now: Instant) {
        if self.failed.last().is_some_and(|at| now.saturating_duration_since(*at) >= FORGIVEN) {
            self.failed.clear();
            self.wait = None;
        }
    }
}

impl Inner {
    fn of(&mut self, source: IpAddr, now: Instant) -> &mut Source {
        if !self.sources.contains_key(&source) && self.sources.len() >= MOST_SOURCES {
            // The quietest goes, and one a Paired device came from after all others: no flood of addresses makes it a stranger.
            let quietest = self.sources.iter().min_by_key(|(_, s)| (s.is_known(now), s.last)).map(|(k, _)| *k);
            if let Some(quietest) = quietest {
                self.sources.remove(&quietest);
            }
        }
        let s = self.sources.entry(source).or_insert_with(|| Source::new(now));
        s.last = now;
        s
    }
}

impl Waits {
    /// A connection came. `None`: it is closed before TLS.
    pub fn knock(self: &Arc<Self>, from: IpAddr, now: Instant) -> Option<Shaking> {
        let source = source(from);
        let mut inner = self.inner.lock().unwrap();
        let mut stranger = true;
        if let Some(s) = inner.sources.get_mut(&source) {
            s.forgive(now);
            stranger = !s.is_known(now);
            let shut = s.wait.is_some_and(|(_, until)| now < until);
            if shut && (stranger || s.slow.take(now).is_err()) {
                return None;
            }
        }
        let (own, all) = (inner.shaking.get(&source).copied().unwrap_or(0), inner.shaking.values().sum::<u32>());
        if all >= HANDSHAKES || stranger && (own >= OF_A_STRANGER || inner.strangers >= OF_STRANGERS) {
            return None;
        }
        inner.strangers += u32::from(stranger);
        *inner.shaking.entry(source).or_default() += 1;
        Some(Shaking { waits: self.clone(), source, stranger })
    }

    /// A handshake from there was refused.
    pub fn failed(&self, from: IpAddr, now: Instant) {
        let mut inner = self.inner.lock().unwrap();
        let s = inner.of(source(from), now);
        s.forgive(now);
        s.failed.push(now);
        if s.failed.len() > FAILURES {
            s.failed.remove(0);
        }
        let wait = match s.wait {
            Some((before, _)) => (before * 2).min(LONGEST_WAIT),
            None if s.failed.len() == FAILURES && now.saturating_duration_since(s.failed[0]) <= WITHIN => FIRST_WAIT,
            None => return,
        };
        s.wait = Some((wait, now + wait));
    }

    /// A Paired device was let in from there.
    pub fn let_in(&self, from: IpAddr, now: Instant) {
        self.inner.lock().unwrap().of(source(from), now).let_in = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 3600;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    /// A clock the test sets, in seconds.
    fn clock() -> impl Fn(u64) -> Instant {
        let start = Instant::now();
        move |s| start + Duration::from_secs(s)
    }

    #[tokio::test]
    async fn five_in_a_minute_shut_a_source_out_and_each_more_doubles_it() {
        let (at, w, bad) = (clock(), Arc::new(Waits::default()), ip("203.0.113.5"));
        for s in 0..4 {
            w.failed(bad, at(s));
        }
        assert!(w.knock(bad, at(4)).is_some(), "four are none");
        w.failed(bad, at(4));
        assert!(w.knock(bad, at(13)).is_none() && w.knock(bad, at(14)).is_some());
        assert!(w.knock(ip("203.0.113.6"), at(5)).is_some(), "its neighbour");
        let mut now = 14;
        for wait in [20, 40, 80, 160, 320, 640, 1280, 2560, 3600, 3600] {
            w.failed(bad, at(now));
            assert!(w.knock(bad, at(now + wait - 1)).is_none(), "{wait}");
            // The longest wait is as long as the time that forgives: the next failure comes a second before.
            now += wait - u64::from(wait == HOUR);
            assert_eq!(w.knock(bad, at(now)).is_some(), wait < HOUR, "{wait}");
        }
        w.failed(bad, at(now));
        for s in 0..4 {
            w.failed(bad, at(now + HOUR + s));
        }
        assert!(w.knock(bad, at(now + HOUR + 4)).is_some(), "an hour without a failure clears the count");
    }

    #[tokio::test]
    async fn slow_failures_are_none_and_a_64_is_one_source() {
        let (at, w) = (clock(), Arc::new(Waits::default()));
        for n in 0..20 {
            w.failed(ip("203.0.113.5"), at(n * 16));
            assert!(w.knock(ip("203.0.113.5"), at(n * 16)).is_some(), "{n}: four a minute");
        }
        for n in 1..=5 {
            w.failed(ip(&format!("2001:db8:0:1::{n}")), at(0));
        }
        assert!(w.knock(ip("2001:db8:0:1:ffff::9"), at(1)).is_none() && w.knock(ip("2001:db8:0:2::1"), at(1)).is_some());
        assert_eq!(source(ip("::ffff:203.0.113.5")), ip("203.0.113.5"));
    }

    #[tokio::test]
    async fn where_a_paired_device_came_from_is_slowed_and_never_shut_out() {
        let (at, w, relay) = (clock(), Arc::new(Waits::default()), ip("198.51.100.7"));
        w.let_in(relay, at(0));
        for _ in 0..50 {
            w.failed(relay, at(10));
        }
        for second in [10, 11, 500] {
            let let_through = (0..100).filter(|_| w.knock(relay, at(second)).is_some()).count();
            assert_eq!(let_through, 10, "second {second}");
        }
        let day = 24 * HOUR;
        for s in 0..5 {
            w.failed(relay, at(day - 10 + s));
        }
        assert!(w.knock(relay, at(day - 1)).is_some(), "known for a day");
        assert!(w.knock(relay, at(day)).is_none(), "and then a stranger");
    }

    #[tokio::test]
    async fn no_source_takes_every_place() {
        let (at, w) = (clock(), Arc::new(Waits::default()));
        let phone = ip("198.51.100.7");
        w.let_in(phone, at(0));
        let mut held: Vec<Shaking> = (0..20).filter_map(|_| w.knock(ip("203.0.113.5"), at(0))).collect();
        assert_eq!(held.len(), OF_A_STRANGER as usize);
        held.extend((1..=200).filter_map(|n| w.knock(ip(&format!("203.0.114.{n}")), at(0))));
        assert_eq!(held.len(), OF_STRANGERS as usize, "many sources");
        let phones: Vec<Shaking> = (0..20).filter_map(|_| w.knock(phone, at(0))).collect();
        assert_eq!(held.len() + phones.len(), HANDSHAKES as usize, "the 65th is closed");
        drop(phones);
        assert!(w.knock(phone, at(0)).is_some());
        held.pop();
        assert!(w.knock(ip("192.0.2.1"), at(0)).is_some(), "a place is free again");
        drop(held);
        let inner = w.inner.lock().unwrap();
        assert!(inner.shaking.is_empty() && inner.strangers == 0);
    }

    #[tokio::test]
    async fn a_flood_of_addresses_drops_the_quietest_and_never_the_phones() {
        let (at, w) = (clock(), Arc::new(Waits::default()));
        let phone = ip("198.51.100.7");
        w.let_in(phone, at(0));
        let nth = |n: u32| IpAddr::from((0x0a00_0000 + n).to_be_bytes());
        for n in 0..MOST_SOURCES as u32 + 100 {
            w.failed(nth(n), at(1 + u64::from(n)));
        }
        let inner = w.inner.lock().unwrap();
        assert_eq!(inner.sources.len(), MOST_SOURCES);
        assert!(inner.sources.contains_key(&phone) && !inner.sources.contains_key(&nth(0)) && inner.sources.contains_key(&nth(MOST_SOURCES as u32)));
    }
}
