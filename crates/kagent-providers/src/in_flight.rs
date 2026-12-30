//! How many chat requests are in flight per provider and model, so that nothing frees a model that is answering (resources.md
//! section 3), and when each was last used, so that a sleeping one can be unloaded (section 3a).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tokio::sync::Notify;

/// `(provider, model)`.
pub type Key = (String, String);

#[derive(Default)]
struct State {
    running: HashMap<Key, u32>,
    /// When the last request began or ended; kept until `forget`.
    used: HashMap<Key, Instant>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Notify,
}

#[derive(Default, Clone)]
pub struct Counts(Arc<Shared>);

/// One request, until dropped.
pub struct Counted {
    counts: Counts,
    key: Key,
}

impl Counts {
    pub fn begin(&self, provider: &str, model: &str) -> Counted {
        let key = (provider.to_string(), model.to_string());
        *self.0.state.lock().unwrap().running.entry(key.clone()).or_default() += 1;
        self.touch(provider, model);
        Counted { counts: self.clone(), key }
    }

    pub fn of(&self, provider: &str, model: &str) -> u32 {
        self.0.state.lock().unwrap().running.get(&(provider.to_string(), model.to_string())).copied().unwrap_or(0)
    }

    /// Something was used now.
    pub fn touch(&self, provider: &str, model: &str) {
        self.0.state.lock().unwrap().used.insert((provider.to_string(), model.to_string()), Instant::now());
        self.0.changed.notify_one();
    }

    /// What was used and is not forgotten, with the time of its last use.
    pub fn used(&self) -> Vec<(Key, Instant)> {
        self.0.state.lock().unwrap().used.iter().map(|(k, at)| (k.clone(), *at)).collect()
    }

    /// Forget a use; one that was used again since `seen`, or is in flight, stays.
    pub fn forget(&self, key: &Key, seen: Instant) {
        let mut s = self.0.state.lock().unwrap();
        if s.used.get(key) == Some(&seen) && !s.running.contains_key(key) {
            s.used.remove(key);
        }
    }

    /// Returns when something was used since the last call.
    pub async fn changed(&self) {
        self.0.changed.notified().await
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        {
            let mut s = self.counts.0.state.lock().unwrap();
            if let Some(n) = s.running.get_mut(&self.key) {
                *n -= 1;
                if *n == 0 {
                    s.running.remove(&self.key);
                }
            }
        }
        self.counts.touch(&self.key.0, &self.key.1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_request_is_counted_until_it_ends_and_its_use_is_kept_until_forgotten() {
        let counts = super::Counts::default();
        let (a, b) = (counts.begin("p", "m"), counts.begin("p", "m"));
        assert_eq!((counts.of("p", "m"), counts.of("p", "other")), (2, 0));
        let (key, at) = counts.used().remove(0);
        counts.forget(&key, at);
        assert_eq!(counts.used().len(), 1, "in flight");
        drop(a);
        drop(b);
        assert_eq!(counts.of("p", "m"), 0);
        let (key, at) = counts.used().remove(0);
        counts.forget(&key, at);
        assert!(counts.used().is_empty());
    }
}
