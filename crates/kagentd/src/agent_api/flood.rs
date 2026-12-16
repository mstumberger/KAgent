//! A token that floods is slowed, then locked (agent-integration.md section 3.2). One count per agent token (by id), and one shared
//! count for wrong tokens (`WRONG`); nothing of a wrong value is kept. Counted in memory and bounded; a restart forgets everything.
//! The owner's token never reaches this module: his routes have their own check (`server::bearer_auth`), which reads no count.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

/// The key of the shared count of wrong tokens (no bearer value, an unknown, revoked or expired one).
pub const WRONG: &str = "wrong";
/// The name the owner sees for it.
pub const WRONG_NAME: &str = "wrong agent tokens";

/// The numbers of the rule (the tests make them small).
#[derive(Debug, Clone)]
pub struct Rules {
    /// Strikes within `window` from which each request waits `slow_delay`.
    pub slow_after: usize,
    /// Strikes within `window` that lock.
    pub lock_after: usize,
    pub window: Duration,
    pub slow_delay: Duration,
    pub first_lock: Duration,
    pub max_lock: Duration,
    /// A count with no lock for this long starts again at `first_lock`, and tells the owner again.
    pub forget_after: Duration,
    /// Counts of tokens kept at most (the count of wrong tokens is one more).
    pub max_counts: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            slow_after: 10,
            lock_after: 30,
            window: Duration::from_secs(60),
            slow_delay: Duration::from_secs(1),
            first_lock: Duration::from_secs(60),
            max_lock: Duration::from_secs(3600),
            forget_after: Duration::from_secs(3600),
            max_counts: 64,
        }
    }
}

struct Count {
    name: String,
    strikes: VecDeque<Instant>,
    until: Option<Instant>,
    /// Locks since the count started again.
    level: u32,
    last_lock: Option<Instant>,
    /// The owner was told of a lock of this count.
    told: bool,
    last_seen: Instant,
}

impl Count {
    fn new(name: &str, now: Instant) -> Self {
        Self { name: name.to_string(), strikes: VecDeque::new(), until: None, level: 0, last_lock: None, told: false, last_seen: now }
    }

    fn locked(&self, now: Instant) -> Option<Duration> {
        self.until.filter(|u| now < *u).map(|u| u - now)
    }
}

/// What a request of a count gets before it is looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Go,
    /// Wait this long, then go on.
    Slow(Duration),
    /// Refused: seconds until the lock ends.
    Locked(u64),
}

/// A lock that a strike just set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    pub key: String,
    pub name: String,
    pub secs: u64,
    pub level: u32,
    /// The owner is told of this one (the first since the count started or was unlocked).
    pub tell: bool,
}

/// A lock as Settings -> Agents lists it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LockView {
    pub token_id: String,
    pub name: String,
    pub until: chrono::DateTime<chrono::Utc>,
    pub secs: u64,
    pub level: u32,
    /// `limits` (a token that kept running into them) or `wrong` (wrong tokens).
    pub reason: &'static str,
}

struct Inner {
    rules: Rules,
    counts: HashMap<String, Count>,
}

pub struct Flood {
    inner: Mutex<Inner>,
}

impl Default for Flood {
    fn default() -> Self {
        Self::with(Rules::default())
    }
}

fn secs_up(d: Duration) -> u64 {
    d.as_secs() + u64::from(d.subsec_nanos() > 0)
}

impl Flood {
    pub fn with(rules: Rules) -> Self {
        Self { inner: Mutex::new(Inner { rules, counts: HashMap::new() }) }
    }

    /// Other numbers (tests).
    #[cfg(test)]
    pub fn set_rules(&self, rules: Rules) {
        self.inner.lock().unwrap().rules = rules;
    }

    /// Whether a request of `key` goes on, waits or is refused. Counts nothing.
    pub fn verdict(&self, key: &str, now: Instant) -> Verdict {
        let mut inner = self.inner.lock().unwrap();
        let rules = inner.rules.clone();
        let Some(c) = inner.counts.get_mut(key) else { return Verdict::Go };
        if let Some(left) = c.locked(now) {
            return Verdict::Locked(secs_up(left).max(1));
        }
        while c.strikes.front().is_some_and(|t| now.duration_since(*t) >= rules.window) {
            c.strikes.pop_front();
        }
        if c.strikes.len() >= rules.slow_after {
            Verdict::Slow(rules.slow_delay)
        } else {
            Verdict::Go
        }
    }

    /// One strike of `key` (named `name` for the owner). `Some` when this strike locked the count.
    pub fn strike(&self, key: &str, name: &str, now: Instant) -> Option<Locked> {
        let mut inner = self.inner.lock().unwrap();
        let rules = inner.rules.clone();
        if !inner.counts.contains_key(key) && key != WRONG {
            make_room(&mut inner.counts, rules.max_counts, now);
        }
        let c = inner.counts.entry(key.to_string()).or_insert_with(|| Count::new(name, now));
        c.name = name.to_string();
        c.last_seen = now;
        if c.locked(now).is_some() {
            return None;
        }
        while c.strikes.front().is_some_and(|t| now.duration_since(*t) >= rules.window) {
            c.strikes.pop_front();
        }
        c.strikes.push_back(now);
        if c.strikes.len() < rules.lock_after {
            return None;
        }
        c.strikes.clear();
        if c.last_lock.is_some_and(|at| now.duration_since(at) >= rules.forget_after) {
            c.level = 0;
            c.told = false;
        }
        c.level += 1;
        let factor = 1u32.checked_shl(c.level - 1).unwrap_or(u32::MAX);
        let length = rules.first_lock.checked_mul(factor).unwrap_or(rules.max_lock).min(rules.max_lock);
        c.until = Some(now + length);
        c.last_lock = Some(now);
        let tell = !c.told;
        c.told = true;
        Some(Locked { key: key.to_string(), name: c.name.clone(), secs: secs_up(length), level: c.level, tell })
    }

    /// The owner unlocks `key`: its lock, strikes, level and "told" are gone. False when it was not locked.
    pub fn unlock(&self, key: &str, now: Instant) -> bool {
        let mut inner = self.inner.lock().unwrap();
        match inner.counts.get(key) {
            Some(c) if c.locked(now).is_some() => {
                inner.counts.remove(key);
                true
            }
            _ => false,
        }
    }

    /// A revoked token: its count is dropped.
    pub fn forget(&self, key: &str) {
        self.inner.lock().unwrap().counts.remove(key);
    }

    /// The locks that hold now.
    pub fn locks(&self, now: Instant) -> Vec<LockView> {
        let inner = self.inner.lock().unwrap();
        let wall = chrono::Utc::now();
        let mut out: Vec<LockView> = inner
            .counts
            .iter()
            .filter_map(|(k, c)| {
                let left = c.locked(now)?;
                Some(LockView {
                    token_id: k.clone(),
                    name: c.name.clone(),
                    until: wall + chrono::Duration::from_std(left).unwrap_or_default(),
                    secs: secs_up(left),
                    level: c.level,
                    reason: if k == WRONG { "wrong" } else { "limits" },
                })
            })
            .collect();
        out.sort_by(|a, b| (a.token_id != WRONG, &a.name).cmp(&(b.token_id != WRONG, &b.name)));
        out
    }

    /// How many counts are kept (tests).
    #[cfg(test)]
    pub fn counts(&self) -> usize {
        self.inner.lock().unwrap().counts.len()
    }
}

/// Room for one more count of a token: the one quiet the longest and not locked goes first (the wrong count never).
fn make_room(counts: &mut HashMap<String, Count>, max: usize, now: Instant) {
    while counts.keys().filter(|k| *k != WRONG).count() >= max {
        let victim = counts
            .iter()
            .filter(|(k, _)| *k != WRONG)
            .min_by_key(|(_, c)| (c.locked(now).is_some(), c.last_seen))
            .map(|(k, _)| k.clone());
        match victim {
            Some(k) => {
                counts.remove(&k);
            }
            None => return,
        }
    }
}

#[cfg(test)]
#[path = "flood_tests.rs"]
mod tests;
