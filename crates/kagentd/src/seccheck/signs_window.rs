//! The events of the last 10 minutes of one server (security-checks.md section 19.1 G7 and G8), in memory only and capped. The rules run
//! over them after each pass and raise only what holds a new event.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv6Addr};

use super::signs_decoys;
use super::signs_event::{LoginEvent, PathClass, WebEvent};
use super::signs_judge::{self, Sign, Timed};
use super::signs_rules::DECOY;

pub const EVENTS_MAX: usize = 20_000;
pub const SOURCES_MAX: usize = 5_000;
/// How long an event is held, by the time of the newest one.
pub const KEEP_SECS: u64 = 600;
/// One alert per rule and source (and account) in this time.
pub const COOLDOWN_SECS: i64 = 3600;
/// The alerts of one pass of one server that are told one by one.
pub const ALERTS_MAX: usize = 5;
/// The addresses that asked for a decoy and are told one by one in one hour (`COOLDOWN_SECS`), apart from `ALERTS_MAX`.
pub const DECOYS_MAX: usize = 20;

/// An IPv6 source is its /64: one machine has that many addresses of its own. The loopback address stays as it is.
pub fn source_of(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(a) if !a.is_loopback() => IpAddr::V6(Ipv6Addr::from(u128::from(a) >> 64 << 64)),
        other => other,
    }
}

/// The logins and the web requests of one source.
type OfOne = (Vec<Timed<LoginEvent>>, Vec<Timed<WebEvent>>);

#[derive(Default)]
pub struct Window {
    logins: Vec<Timed<LoginEvent>>,
    web: Vec<Timed<WebEvent>>,
    /// The requests for decoys, held apart too: no amount of other requests pushes one out.
    decoys: Vec<Timed<WebEvent>>,
    /// Events that went because of a cap and would still be in the window.
    pub dropped: u64,
    dropped_at: u64,
    raised: HashMap<(&'static str, Option<IpAddr>, u64), i64>,
    /// The sources that got no alert of their own in the last look.
    pub further: usize,
    /// The same for the addresses that asked for a decoy.
    pub further_decoys: usize,
    /// A number for each account that many addresses failed for, to tell its alert from another account's without naming it.
    ordinals: HashMap<u64, u64>,
    last_ordinal: u64,
}

impl Window {
    pub fn len(&self) -> usize {
        self.logins.len() + self.web.len()
    }

    #[cfg(test)]
    pub fn sources(&self) -> usize {
        self.newest_of_sources().len()
    }

    fn newest_of_sources(&self) -> HashMap<IpAddr, u64> {
        let mut out: HashMap<IpAddr, u64> = HashMap::new();
        let all = self.logins.iter().map(|e| (e.event.source, e.event.at)).chain(self.web.iter().map(|e| (e.event.source, e.event.at)));
        for (source, at) in all {
            let held = out.entry(source).or_default();
            *held = (*held).max(at);
        }
        out
    }

    /// Adds the events of one pass as new ones, then holds the caps: the oldest go.
    pub fn add(&mut self, logins: impl IntoIterator<Item = LoginEvent>, web: impl IntoIterator<Item = WebEvent>) {
        self.logins.extend(logins.into_iter().map(|e| Timed { at: e.at, event: LoginEvent { source: source_of(e.source), ..e }, fresh: true }));
        let web: Vec<Timed<WebEvent>> = web.into_iter().map(|e| Timed { at: e.at, event: WebEvent { source: source_of(e.source), ..e }, fresh: true }).collect();
        self.decoys.extend(web.iter().filter(|e| e.event.class == PathClass::Decoy).copied());
        self.decoys.sort_by_key(|e| e.at);
        let over = self.decoys.len().saturating_sub(EVENTS_MAX);
        if let Some(last) = self.decoys.drain(..over).next_back() {
            self.dropped_at = self.dropped_at.max(last.at);
            self.dropped += over as u64;
        }
        self.web.extend(web);
        self.logins.sort_by_key(|e| e.at);
        self.web.sort_by_key(|e| e.at);
        let over = self.len().saturating_sub(EVENTS_MAX);
        if over > 0 {
            let (mut l, mut w) = (0, 0);
            while l + w < over {
                let login_older = self.logins.get(l).is_some_and(|a| self.web.get(w).is_none_or(|b| a.at <= b.at));
                let at = if login_older { self.logins[l].at } else { self.web[w].at };
                self.dropped_at = self.dropped_at.max(at);
                if login_older {
                    l += 1;
                } else {
                    w += 1;
                }
            }
            self.logins.drain(..l);
            self.web.drain(..w);
            self.dropped += over as u64;
        }
        let newest = self.newest_of_sources();
        if newest.len() > SOURCES_MAX {
            let mut by_age: Vec<(u64, IpAddr)> = newest.into_iter().map(|(source, at)| (at, source)).collect();
            by_age.sort();
            by_age.truncate(by_age.len() - SOURCES_MAX);
            self.dropped_at = self.dropped_at.max(by_age.last().map_or(0, |g| g.0));
            let gone: HashSet<IpAddr> = by_age.into_iter().map(|g| g.1).collect();
            let before = self.len();
            self.logins.retain(|e| !gone.contains(&e.event.source));
            self.web.retain(|e| !gone.contains(&e.event.source));
            self.dropped += (before - self.len()) as u64;
        }
    }

    /// What the rules find in the window. A trusted source takes no part; behind a proxy the web log takes none. Afterwards the events
    /// are old ones and those past the window go.
    pub fn judge(&mut self, behind_proxy: bool, trusted: &dyn Fn(IpAddr) -> bool, now: i64) -> Vec<Sign> {
        let mut per: BTreeMap<IpAddr, OfOne> = BTreeMap::new();
        for e in self.logins.iter().filter(|e| !trusted(e.event.source)) {
            per.entry(e.event.source).or_default().0.push(*e);
        }
        if !behind_proxy {
            for e in self.web.iter().filter(|e| !trusted(e.event.source)) {
                per.entry(e.event.source).or_default().1.push(*e);
            }
        }
        let mut found: Vec<Sign> = per.iter().flat_map(|(source, (logins, web))| signs_judge::of_source(*source, logins, web)).collect();
        let logins: Vec<Timed<LoginEvent>> = self.logins.iter().filter(|e| !trusted(e.event.source)).copied().collect();
        found.extend(signs_judge::spread_accounts(&logins));
        self.raised.retain(|_, at| now - *at < COOLDOWN_SECS && now >= *at);
        found.retain(|s| !self.raised.contains_key(&(s.rule, s.source, s.account)));
        let mut decoys = signs_decoys::signs(&self.decoys, behind_proxy, trusted);
        decoys.retain(|s| !self.raised.contains_key(&(s.rule, s.source, s.account)));
        decoys.sort_by_key(|s| Reverse(s.count));
        // A budget of the hour: what was told in it is in `raised`.
        let told = self.raised.keys().filter(|k| k.0 == DECOY).count();
        self.further_decoys = decoys.split_off(decoys.len().min(DECOYS_MAX.saturating_sub(told))).len();
        // The highest severity first; only what is told is quiet for an hour.
        found.sort_by_key(|s| (Reverse(s.severity()), Reverse(s.count)));
        // Decoys come first, and take no place of the other rules: else anyone who read robots.txt could silence those.
        let rest = found.split_off(found.len().min(ALERTS_MAX));
        self.further = rest.iter().map(|s| (s.source, s.account)).collect::<HashSet<_>>().len();
        let mut found: Vec<Sign> = decoys.into_iter().chain(found).collect();
        for sign in &mut found {
            self.raised.insert((sign.rule, sign.source, sign.account), now);
            if sign.source.is_none() && sign.rule != DECOY {
                let next = (self.last_ordinal + 1).max(u64::try_from(now).unwrap_or(0));
                sign.ordinal = *self.ordinals.entry(sign.account).or_insert(next);
                self.last_ordinal = self.last_ordinal.max(sign.ordinal);
            }
        }
        self.age();
        found
    }

    fn age(&mut self) {
        let newest = [self.logins.last().map(|e| e.at), self.web.last().map(|e| e.at), self.decoys.last().map(|e| e.at)].into_iter().flatten().max().unwrap_or(0);
        self.logins.retain(|e| newest - e.at < KEEP_SECS);
        self.web.retain(|e| newest - e.at < KEEP_SECS);
        self.decoys.retain(|e| newest - e.at < KEEP_SECS);
        self.decoys.iter_mut().for_each(|e| e.fresh = false);
        self.logins.iter_mut().for_each(|e| e.fresh = false);
        self.web.iter_mut().for_each(|e| e.fresh = false);
        if newest.saturating_sub(self.dropped_at) >= KEEP_SECS {
            self.dropped = 0;
        }
    }
}
