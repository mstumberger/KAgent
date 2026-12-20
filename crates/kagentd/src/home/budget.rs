//! The count of a conversation's actions since the owner's last message (home-assistant.md section 6.6): a model that loops, or text
//! that tells it to switch everything again and again, stops at `home.maxActsPerTurn` until the owner speaks or writes. And `Bounded`,
//! the map the tool keeps its small records in: past its size it forgets the oldest entry, never all of them (a flood of conversations
//! would otherwise reset every count). A subagent's actions count against the conversation that started it (section 6.6).

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Mutex;

use kagent_core::agent::MAX_PARENTS;
use kagent_core::session::SessionStore;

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
    /// The records of the sessions, to find the conversation a subagent belongs to; `None` (a test of the tool alone): each session counts
    /// for itself.
    sessions: Option<SessionStore>,
}

impl Budget {
    pub fn with_sessions(sessions: SessionStore) -> Self {
        Self { sessions: Some(sessions), ..Self::default() }
    }

    /// The conversation whose count an action of `session` takes (section 6.6): the top of its parents, at most `MAX_PARENTS` up. A
    /// subagent's or a workflow worker's action counts against the conversation that started it, so N subagents do not get N counts. A
    /// session with no parent (a chat, a scheduled task, a run) is its own; so is an outside agent's call (`agent:<token>`) and an empty
    /// id, which have no record. A record on the way that cannot be read, or a chain longer than the cap (a cycle), refuses: its count is
    /// not known, and a fresh count would let it act again.
    async fn conversation(&self, session: &str) -> Result<String, String> {
        let mut id = session.to_string();
        let Some(store) = &self.sessions else { return Ok(id) };
        if id.is_empty() || id.starts_with("agent:") {
            return Ok(id);
        }
        for _ in 0..=MAX_PARENTS {
            let meta = store.meta(&id).await.map_err(|_| "not executed: the record of this conversation (or of the one that started it) cannot be read, so its count of actions (home.maxActsPerTurn) is not known. Nothing was sent to Home Assistant.".to_string())?;
            match meta.parent.filter(|p| !p.is_empty()) {
                Some(parent) if parent != id => id = parent,
                _ => return Ok(id),
            }
        }
        Err(format!("not executed: this conversation was started from more than {MAX_PARENTS} others in a row, so the conversation its actions count against is not known (home.maxActsPerTurn). Nothing was sent to Home Assistant."))
    }

    /// Whether `session` may run one more action now; `count` takes it. The count is its conversation's, and starts again on that
    /// conversation's next owner turn.
    pub async fn take(&self, session: &str, max: u32, count: bool) -> Result<(), String> {
        let key = self.conversation(session).await?;
        let turns = kagent_core::tools::message::owner_turns(&key);
        let mut acts = self.acts.lock().unwrap();
        let e = acts.update(key, |old| old.filter(|(t, _)| *t == turns).unwrap_or((turns, 0)));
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

    #[tokio::test]
    async fn a_flood_of_conversations_does_not_reset_a_count() {
        let b = Budget::default();
        let s = format!("budget-{}", uuid::Uuid::new_v4());
        b.take(&s, 1, true).await.unwrap();
        assert!(b.take(&s, 1, false).await.is_err());
        for i in 0..KEEP - 1 {
            b.take(&format!("other-{i}"), 1, false).await.unwrap();
        }
        assert!(b.take(&s, 1, false).await.is_err(), "still used up");
    }
}
