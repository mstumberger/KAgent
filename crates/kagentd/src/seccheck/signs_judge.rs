//! The six rules over the events of one window (security-checks.md section 19.4). Pure: events in, signs out. A sign holds addresses,
//! counts, times, status numbers and class names.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::Hash;
use std::net::IpAddr;

use super::signs_event::{Login, LoginEvent, Method, PathClass, WebEvent};
use super::signs_rules::*;
use crate::watch::Severity;

/// An event of the window; `fresh`: it came with the pass that is judged.
#[derive(Debug, Clone, Copy)]
pub struct Timed<T> {
    pub at: u64,
    pub event: T,
    pub fresh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sign {
    pub rule: &'static str,
    /// `None`: many addresses against one account.
    pub source: Option<IpAddr>,
    /// Those addresses, a few of them.
    pub sources: Vec<IpAddr>,
    /// The hash of that account, for the cooldown only.
    pub account: u64,
    /// Given by the window to a sign without a source.
    pub ordinal: u64,
    pub count: u64,
    /// The second number of the rule: refused paths, or refusals.
    pub other: u64,
    pub from: u64,
    pub to: u64,
    pub statuses: BTreeSet<u16>,
    pub classes: BTreeSet<&'static str>,
    pub bytes: u64,
}

impl Sign {
    pub(super) fn new(rule: &'static str, source: Option<IpAddr>, count: usize, from: u64, to: u64) -> Self {
        Self { rule, source, sources: Vec::new(), account: 0, ordinal: 0, count: count as u64, other: 0, from, to, statuses: BTreeSet::new(), classes: BTreeSet::new(), bytes: 0 }
    }

    /// One account failing from many addresses happens to every server that has a `root`: that half of the spray is for review.
    pub fn severity(&self) -> Severity {
        if self.rule == LOGIN_SPRAY && self.source.is_none() {
            Severity::Review
        } else {
            rule_of(self.rule).severity
        }
    }

    fn with_web<'a>(mut self, events: impl Iterator<Item = &'a Timed<WebEvent>>) -> Self {
        for e in events {
            self.statuses.insert(e.event.status);
            self.classes.insert(class_name(e.event.class));
            self.bytes = self.bytes.saturating_add(e.event.bytes);
        }
        self
    }
}

pub fn class_name(class: PathClass) -> &'static str {
    match class {
        PathClass::Sensitive => "sensitive",
        PathClass::Login => "login",
        PathClass::Numbered { .. } => "numbered",
        PathClass::Listing => "listing",
        PathClass::Decoy => "decoy",
        PathClass::Other => "other",
    }
}

/// For each end `j` the first `i` whose event is less than `window` older, and whether `i..=j` holds a new one. `entered` and `left`
/// keep the caller's counts in step.
fn slide<T>(events: &[Timed<T>], window: u64, mut visit: impl FnMut(Step<'_, T>)) {
    let (mut i, mut fresh) = (0, 0usize);
    for (j, e) in events.iter().enumerate() {
        fresh += usize::from(e.fresh);
        visit(Step::Entered(e));
        while e.at.saturating_sub(events[i].at) >= window {
            fresh -= usize::from(events[i].fresh);
            visit(Step::Left(&events[i]));
            i += 1;
        }
        visit(Step::Window(i, j, fresh > 0));
    }
}

enum Step<'a, T> {
    Entered(&'a Timed<T>),
    Left(&'a Timed<T>),
    Window(usize, usize, bool),
}

/// The largest window with at least `threshold` distinct keys and a new event.
fn distinct<T, K: Hash + Eq>(events: &[Timed<T>], rule: &Rule, key: impl Fn(&T) -> K) -> Option<(usize, usize, usize)> {
    let mut held: HashMap<K, usize> = HashMap::new();
    let mut best: Option<(usize, usize, usize)> = None;
    slide(events, rule.window, |step| match step {
        Step::Entered(e) => *held.entry(key(&e.event)).or_default() += 1,
        Step::Left(e) => {
            let k = key(&e.event);
            if let Some(n) = held.get_mut(&k) {
                *n -= 1;
                if *n == 0 {
                    held.remove(&k);
                }
            }
        }
        Step::Window(i, j, fresh) => {
            if fresh && held.len() >= rule.threshold && best.is_none_or(|b| held.len() >= b.2) {
                best = Some((i, j, held.len()));
            }
        }
    });
    best
}

fn probe_burst(source: IpAddr, web: &[Timed<WebEvent>]) -> Option<Sign> {
    let asked: Vec<Timed<WebEvent>> = web.iter().filter(|e| e.event.class == PathClass::Sensitive || e.event.status == 404).copied().collect();
    let rule = rule_of(PROBE_BURST);
    let mut best: Option<(usize, usize)> = None;
    slide(&asked, rule.window, |step| {
        if let Step::Window(i, j, true) = step {
            if j - i + 1 >= rule.threshold && best.is_none_or(|(a, b)| j - i >= b - a) {
                best = Some((i, j));
            }
        }
    });
    best.map(|(i, j)| Sign::new(PROBE_BURST, Some(source), j - i + 1, asked[i].at, asked[j].at).with_web(asked[i..=j].iter()))
}

fn failures(logins: &[Timed<LoginEvent>]) -> Vec<Timed<LoginEvent>> {
    logins.iter().filter(|e| e.event.outcome != Login::Accepted).copied().collect()
}

fn spray(source: IpAddr, logins: &[Timed<LoginEvent>]) -> Option<Sign> {
    let failed = failures(logins);
    distinct(&failed, rule_of(LOGIN_SPRAY), |e| e.account).map(|(i, j, n)| Sign::new(LOGIN_SPRAY, Some(source), n, failed[i].at, failed[j].at))
}

/// The other half of the spray: one account failing from many addresses.
pub fn spread_accounts(logins: &[Timed<LoginEvent>]) -> Vec<Sign> {
    let mut per: BTreeMap<u64, Vec<Timed<LoginEvent>>> = BTreeMap::new();
    for e in failures(logins) {
        per.entry(e.event.account).or_default().push(e);
    }
    let rule = rule_of(LOGIN_SPRAY);
    per.iter()
        .filter_map(|(account, failed)| {
            let (i, j, n) = distinct(failed, rule, |e| e.source)?;
            let mut sign = Sign::new(LOGIN_SPRAY, None, n, failed[i].at, failed[j].at);
            sign.account = *account;
            let sources: BTreeSet<IpAddr> = failed[i..=j].iter().map(|e| e.event.source).collect();
            sign.sources = sources.into_iter().take(rule.threshold).collect();
            Some(sign)
        })
        .collect()
}

/// How many tries the lines of each kind stand for. One try can leave a line of several kinds ("Invalid user" and "Failed password" for
/// an account sshd does not have, "Connection closed" after either): the kind with the most lines is the count.
fn count_failures(failed: usize, invalid: usize, closed: usize) -> usize {
    failed.max(invalid).max(closed)
}

fn after_failures(source: IpAddr, logins: &[Timed<LoginEvent>]) -> Option<Sign> {
    let rule = rule_of(LOGIN_AFTER);
    let failed = failures(logins);
    let before = |kind: Login| {
        let mut sums = vec![0usize];
        for e in &failed {
            sums.push(sums[sums.len() - 1] + usize::from(e.event.outcome == kind));
        }
        sums
    };
    let (wrong_before, invalid_before, closed_before) = (before(Login::Failed), before(Login::Invalid), before(Login::Closed));
    let mut fresh_before = vec![0usize];
    for e in &failed {
        fresh_before.push(fresh_before[fresh_before.len() - 1] + usize::from(e.fresh));
    }
    logins.iter().rev().filter(|e| e.event.outcome == Login::Accepted).find_map(|a| {
        let end = failed.partition_point(|f| f.at <= a.at);
        let start = failed.partition_point(|f| f.at.saturating_add(rule.window) <= a.at).min(end);
        let of = |sums: &[usize]| sums[end] - sums[start];
        let n = count_failures(of(&wrong_before), of(&invalid_before), of(&closed_before));
        let fresh = a.fresh || fresh_before[end] > fresh_before[start];
        (fresh && n >= rule.threshold).then(|| Sign::new(LOGIN_AFTER, Some(source), n, failed[start].at, a.at))
    })
}

/// Among the numbers near `number`, a set within the span with enough distinct ones, more than half of its requests refused or missing.
fn walked(held: &BTreeMap<u64, (usize, usize)>, number: u64, threshold: usize) -> Option<(usize, usize)> {
    let near: Vec<(u64, (usize, usize))> = held.range(number.saturating_sub(OBJECT_SPAN)..=number.saturating_add(OBJECT_SPAN)).map(|(k, v)| (*k, *v)).collect();
    if near.len() < threshold {
        return None;
    }
    let (mut right, mut asked, mut refused) = (0, 0usize, 0usize);
    for left in 0..near.len() {
        while right < near.len() && near[right].0 - near[left].0 <= OBJECT_SPAN {
            asked += near[right].1 .0;
            refused += near[right].1 .1;
            right += 1;
        }
        if right - left >= threshold && refused * 2 > asked {
            return Some((right - left, refused));
        }
        asked -= near[left].1 .0;
        refused -= near[left].1 .1;
    }
    None
}

fn object_walk(source: IpAddr, web: &[Timed<WebEvent>]) -> Option<Sign> {
    let rule = rule_of(OBJECT_WALK);
    let mut per: BTreeMap<u64, Vec<Timed<WebEvent>>> = BTreeMap::new();
    for e in web {
        if let PathClass::Numbered { under, .. } = e.event.class {
            per.entry(under).or_default().push(*e);
        }
    }
    let number = |e: &WebEvent| match e.class {
        PathClass::Numbered { number, .. } => number,
        _ => 0,
    };
    let refused = |e: &WebEvent| usize::from(matches!(e.status, 401 | 403 | 404));
    per.values().filter(|w| w.len() >= rule.threshold).find_map(|walk| {
        let mut held: BTreeMap<u64, (usize, usize)> = BTreeMap::new();
        let mut best: Option<(usize, usize, usize, usize)> = None;
        let mut entered = 0;
        slide(walk, rule.window, |step| match step {
            Step::Entered(e) => {
                entered = number(&e.event);
                let n = held.entry(entered).or_default();
                (n.0, n.1) = (n.0 + 1, n.1 + refused(&e.event));
            }
            Step::Left(e) => {
                let k = number(&e.event);
                if let Some(n) = held.get_mut(&k) {
                    (n.0, n.1) = (n.0 - 1, n.1 - refused(&e.event));
                    if n.0 == 0 {
                        held.remove(&k);
                    }
                }
            }
            Step::Window(i, j, true) => {
                if let Some((paths, no)) = walked(&held, entered, rule.threshold) {
                    if best.is_none_or(|b| paths >= b.2) {
                        best = Some((i, j, paths, no));
                    }
                }
            }
            Step::Window(..) => {}
        });
        best.map(|(i, j, paths, no)| {
            let mut sign = Sign::new(OBJECT_WALK, Some(source), paths, walk[i].at, walk[j].at).with_web(walk[i..=j].iter());
            sign.other = no as u64;
            sign
        })
    })
}

/// One thing a source did that counts towards a stage.
#[derive(Debug, Clone, Copy)]
enum Deed {
    Look = 0,
    Listing = 1,
    Probe = 2,
    Post = 3,
    Failed = 4,
    Invalid = 5,
    Closed = 6,
}

fn multi_stage(source: IpAddr, logins: &[Timed<LoginEvent>], web: &[Timed<WebEvent>]) -> Option<Sign> {
    let rule = rule_of(MULTI_STAGE);
    let from_web = web.iter().filter_map(|e| {
        let deed = match (e.event.class, e.event.method) {
            (PathClass::Other, Method::Get) if e.event.status == 200 => Deed::Look,
            (PathClass::Listing, _) => Deed::Listing,
            (PathClass::Sensitive, _) => Deed::Probe,
            (PathClass::Login, Method::Post) if matches!(e.event.status, 401 | 403 | 429) => Deed::Post,
            _ => return None,
        };
        Some(Timed { at: e.at, event: deed, fresh: e.fresh })
    });
    let from_logins = logins.iter().filter_map(|e| {
        let deed = match e.event.outcome {
            Login::Failed => Deed::Failed,
            Login::Invalid => Deed::Invalid,
            Login::Closed => Deed::Closed,
            Login::Accepted => return None,
        };
        Some(Timed { at: e.at, event: deed, fresh: e.fresh })
    });
    let mut deeds: Vec<Timed<Deed>> = from_web.chain(from_logins).collect();
    deeds.sort_by_key(|d| d.at);
    let mut n = [0usize; 7];
    let mut best: Option<(usize, usize, usize, [usize; 7])> = None;
    slide(&deeds, rule.window, |step| match step {
        Step::Entered(d) => n[d.event as usize] += 1,
        Step::Left(d) => n[d.event as usize] -= 1,
        Step::Window(i, j, true) => {
            let [looks, listings, probes, posts, failed, invalid, closed] = n;
            let logging_in = posts >= STAGE_LOGINS || count_failures(failed, invalid, closed) >= STAGE_LOGINS;
            let stages = [looks >= STAGE_LOOKS, listings >= STAGE_LISTINGS, probes >= STAGE_PROBES, logging_in].iter().filter(|s| **s).count();
            // Without probing it is someone using the site.
            if stages >= rule.threshold && probes >= STAGE_PROBES && best.is_none_or(|b| stages >= b.2) {
                best = Some((i, j, stages, n));
            }
        }
        Step::Window(..) => {}
    });
    best.map(|(i, j, stages, n)| {
        let (from, to) = (deeds[i].at, deeds[j].at);
        let mut sign = Sign::new(MULTI_STAGE, Some(source), stages, from, to);
        sign.other = n.iter().sum::<usize>() as u64;
        let seen = web.iter().filter(|e| e.at >= from && e.at <= to);
        sign.with_web(seen)
    })
}

fn persists(source: IpAddr, web: &[Timed<WebEvent>]) -> Option<Sign> {
    let rule = rule_of(PERSISTS);
    let refusals: Vec<usize> = (0..web.len()).filter(|i| matches!(web[*i].event.status, 401 | 403 | 429)).collect();
    let mut fresh_before = vec![0usize];
    for e in web {
        fresh_before.push(fresh_before[fresh_before.len() - 1] + usize::from(e.fresh));
    }
    let mut next = 0;
    (0..web.len()).find_map(|i| {
        while refusals.get(next).is_some_and(|r| *r < i) {
            next += 1;
        }
        // The refusal that fills the count, seen from `i`.
        let full = *refusals.get(next + rule.threshold - 1)?;
        let end = web.partition_point(|e| e.at < web[i].at.saturating_add(rule.window));
        let after = end.checked_sub(full + 1)?;
        (after >= rule.threshold && fresh_before[end] > fresh_before[i]).then(|| {
            let mut sign = Sign::new(PERSISTS, Some(source), after, web[i].at, web[end - 1].at).with_web(web[i..end].iter());
            sign.other = rule.threshold as u64;
            sign
        })
    })
}

/// Every rule that holds for one source; both lists in the order of time.
pub fn of_source(source: IpAddr, logins: &[Timed<LoginEvent>], web: &[Timed<WebEvent>]) -> Vec<Sign> {
    [probe_burst(source, web), spray(source, logins), after_failures(source, logins), object_walk(source, web), multi_stage(source, logins, web), persists(source, web)]
        .into_iter()
        .flatten()
        .collect()
}
