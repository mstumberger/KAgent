//! The count of a conversation's actions since the owner's last message (home-assistant.md section 6.6): a model that loops, or text
//! that tells it to switch everything again and again, stops at `home.maxActsPerTurn` until the owner speaks or writes. And `Bounded`,
//! the map the tool keeps its small records in: past its size it forgets the oldest entry, never all of them (a flood of conversations
//! would otherwise reset every count).

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Mutex;

/// How many entries each of the tool's records keeps.
pub const KEEP: usize = 2000;

/// A map that holds at most `KEEP` entries; a new key past that drops the entry written longest ago.
pub struct Bounded<K, V> {
    map: HashMap<K, (u64, V)>,
    next: u64,
}

impl<K, V> Default for Bounded<K, V> {
    fn default() -> Self {
        Self { map: HashMap::new(), next: 0 }
    }
}

impl<K: Eq + Hash + Clone, V> Bounded<K, V> {
    pub fn get<Q: Hash + Eq + ?Sized>(&self, k: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.map.get(k).map(|(_, v)| v)
    }

    pub fn remove<Q: Hash + Eq + ?Sized>(&mut self, k: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        self.map.remove(k).map(|(_, v)| v)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.map.len()
    }

    /// Writes `k` from what it held (`None`: nothing); it counts as the newest entry.
    pub fn update(&mut self, k: K, f: impl FnOnce(Option<V>) -> V) -> &mut V {
        let old = self.map.remove(&k).map(|(_, v)| v);
        if self.map.len() >= KEEP {
            if let Some(oldest) = self.map.iter().min_by_key(|(_, (n, _))| *n).map(|(k, _)| k.clone()) {
                self.map.remove(&oldest);
            }
        }
        self.next += 1;
        &mut self.map.entry(k).or_insert((self.next, f(old))).1
    }

    pub fn insert(&mut self, k: K, v: V) {
        self.update(k, |_| v);
    }
}

#[derive(Default)]
pub struct Budget {
    /// By conversation: the owner's turns seen (`tools::message::owner_turns`) and the actions since.
    acts: Mutex<Bounded<String, (u64, u32)>>,
}

impl Budget {
    /// Whether `session` may run one more action now; `count` takes it.
    pub fn take(&self, session: &str, max: u32, count: bool) -> Result<(), String> {
        let turns = kagent_core::tools::message::owner_turns(session);
        let mut acts = self.acts.lock().unwrap();
        let e = acts.update(session.to_string(), |old| old.filter(|(t, _)| *t == turns).unwrap_or((turns, 0)));
        if e.1 >= max {
            return Err(format!("not executed: {max} actions since the owner's last message (home.maxActsPerTurn). Nothing was sent to Home Assistant; tell the owner what is left and wait for their answer."));
        }
        if count {
            e.1 += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn past_its_size_the_oldest_entry_goes_and_the_rest_stay() {
        let mut m: Bounded<usize, usize> = Bounded::default();
        for i in 0..KEEP {
            m.insert(i, i);
        }
        m.insert(0, 100); // written again: now the newest
        m.insert(KEEP, KEEP);
        assert_eq!(m.len(), KEEP);
        assert_eq!(m.get(&1), None, "the oldest went");
        assert_eq!(m.get(&0), Some(&100));
        assert_eq!(m.get(&2), Some(&2));
        assert_eq!(m.get(&KEEP), Some(&KEEP));
    }

    #[test]
    fn a_flood_of_conversations_does_not_reset_a_count() {
        let b = Budget::default();
        let s = format!("budget-{}", uuid::Uuid::new_v4());
        b.take(&s, 1, true).unwrap();
        assert!(b.take(&s, 1, false).is_err());
        for i in 0..KEEP - 1 {
            b.take(&format!("other-{i}"), 1, false).unwrap();
        }
        assert!(b.take(&s, 1, false).is_err(), "still used up");
    }
}
