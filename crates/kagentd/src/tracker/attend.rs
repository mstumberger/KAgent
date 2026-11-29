//! What the tracker does about what it sees (time-tracker.md sections 6 and 7): asks the switching question. It owns the asker's state
//! and the evidence cache, and says what to deliver; `ticket.rs` delivers it.

use std::collections::HashMap;

use super::attribution::{key_in, project_of};
use super::engine::Tick;
use super::env::Env;
use super::settings::TrackerSection;
use super::store::Store;
use super::switch::{Asker, Question};

/// The in-progress ticket of a folder is looked for again after this many seconds (the ticket files are read from disk).
const CACHE_SECS: i64 = 60;

#[derive(Default)]
pub struct Attend {
    pub asker: Asker,
    cache: HashMap<String, (i64, Option<String>)>,
}

/// What a tick asks to be delivered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    Ask(Question),
}

impl Attend {
    fn in_progress(&mut self, env: &dyn Env, folder: &str, now: i64) -> Option<String> {
        if let Some((at, found)) = self.cache.get(folder) {
            if now - at < CACHE_SECS {
                return found.clone();
            }
        }
        let found = env.in_progress(folder);
        self.cache.insert(folder.to_string(), (now, found.clone()));
        found
    }

    pub fn after_tick(&mut self, tick: &Tick, now: i64, cfg: &TrackerSection, store: &Store, env: &dyn Env, current: Option<&str>) -> Vec<Out> {
        if !cfg.enabled {
            self.asker = Asker::default();
            return Vec::new();
        }
        let latest = tick.sample.as_ref().map(|s| {
            let found = key_in(&s.branch, true).or_else(|| key_in(&s.title, false)).or_else(|| (!s.folder.is_empty()).then(|| self.in_progress(env, &s.folder, now)).flatten());
            (found, project_of(&s.folder, &s.project))
        });
        let decided = |project: &str, ticket: &str, since: i64| store.decided(project, ticket, since);
        self.asker.observe(now, latest, current, &cfg.switch, tick.call, &decided).into_iter().map(Out::Ask).collect()
    }
}
