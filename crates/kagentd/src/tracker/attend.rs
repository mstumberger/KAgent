//! What the tracker does about what it sees (time-tracker.md sections 6 and 7): asks the switching question. It owns the asker's state
//! and the evidence cache, and says what to deliver; `ticket.rs` delivers it.

use std::collections::HashMap;

use chrono::NaiveDateTime;

use super::attribution::{key_in, project_of};
use super::breaks::{Breaks, Reminder};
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
    pub breaks: Breaks,
    pub review: super::review::Review,
    cache: HashMap<String, (i64, Option<String>)>,
}

/// What a tick asks to be delivered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    Ask(Question),
    Remind(Reminder),
    /// The review notice of a day (time-tracker.md section 13.6): it only opens the Time view.
    Review(chrono::NaiveDate),
}

/// The seconds of work recorded on the local day that `now` is in.
pub fn worked_secs(store: &Store, now: i64) -> i64 {
    use chrono::TimeZone;
    let Some(at) = chrono::Local.timestamp_opt(now, 0).single() else { return 0 };
    let Some(start) = at.date_naive().and_hms_opt(0, 0, 0).and_then(|d| chrono::Local.from_local_datetime(&d).earliest()) else { return 0 };
    store.between(start.timestamp(), start.timestamp() + 86_400).map(|a| a.iter().filter(|x| x.kind == super::Kind::Work).map(|x| (x.end - x.start).max(0)).sum()).unwrap_or(0)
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

    pub fn after_tick(&mut self, tick: &Tick, now: i64, local: NaiveDateTime, cfg: &TrackerSection, store: &Store, env: &dyn Env, current: Option<&str>) -> Vec<Out> {
        if !cfg.enabled {
            self.asker = Asker::default();
            return Vec::new();
        }
        let latest = tick.sample.as_ref().map(|s| {
            let found = key_in(&s.branch, true).or_else(|| key_in(&s.title, false)).or_else(|| (!s.folder.is_empty()).then(|| self.in_progress(env, &s.folder, now)).flatten());
            (found, project_of(&s.folder, &s.project))
        });
        let decided = |project: &str, ticket: &str, since: i64| store.decided(project, ticket, since);
        let mut outs: Vec<Out> = self.asker.observe(now, latest, current, &cfg.switch, tick.call, &decided).into_iter().map(Out::Ask).collect();
        let worked = || worked_secs(store, now);
        outs.extend(self.breaks.tick(now, local, tick.active, cfg, &worked).into_iter().map(Out::Remind));
        outs.extend(self.review.due(local, cfg).map(Out::Review));
        outs
    }
}
