//! The running part (markets.md section 4): one pass over the feeds that are due. Nothing at all while the feature is off.

use super::feeds::{active, FeedDef};
use super::fetch::{due, failed, FeedState, Outcome};
use super::Markets;

/// How often the loop looks at the clock (seconds).
const TICK: u64 = 30;

impl Markets {
    /// One feed: fetch when it is due, keep its state, ingest what is new. Returns the events changed.
    pub async fn read_feed(&self, def: &FeedDef, force: bool) -> Vec<String> {
        let now = self.clock.now();
        let mut state = self.store.feed_state(&def.id);
        if !force && !due(&state, now) {
            return Vec::new();
        }
        // A forced read still keeps the 5 minute rule.
        if force && now - state.last_fetch < super::fetch::MIN_INTERVAL && state.last_fetch > 0 {
            return Vec::new();
        }
        let result = self.reader.fetch(&def.url, state.etag.as_deref(), state.last_modified.as_deref()).await;
        let mut changed = Vec::new();
        match result {
            Ok(Outcome::NotModified) => state = FeedState { last_fetch: now, last_ok: now, failures: 0, next_try: 0, error: String::new(), ..state },
            Ok(Outcome::Feed { feed, etag, last_modified }) => {
                changed = self.ingest(&def.id, &def.name, &feed.items, now);
                state = FeedState { etag, last_modified, last_fetch: now, last_ok: now, failures: 0, next_try: 0, error: String::new(), title: feed.title, items: feed.items.len() as u32, ..state };
            }
            Err(why) => state = failed(state, now, &why),
        }
        let _ = self.store.save_feed_state(&state);
        changed
    }

    /// One pass: every feed that is due. Does nothing when the feature is off.
    pub async fn tick(&self) -> Vec<String> {
        // The ECB rates have their own switch (markets.md section 14.11): they are read only when the owner turned the conversion on.
        self.fx_refresh().await;
        let cfg = self.config();
        if !cfg.enabled {
            return Vec::new();
        }
        let mut changed = Vec::new();
        for def in active(&cfg) {
            for id in self.read_feed(&def, false).await {
                if !changed.contains(&id) {
                    changed.push(id);
                }
            }
        }
        self.enrich(&changed).await;
        for id in self.poll_prices().await {
            if !changed.contains(&id) {
                changed.push(id);
            }
        }
        self.announce().await;
        let _ = self.store.prune(self.clock.now());
        changed
    }

    pub fn start(self: &std::sync::Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                me.tick().await;
                tokio::time::sleep(tick_wait()).await;
            }
        });
    }
}

/// The wait between two passes over the feeds and prices: 30 s, and on battery 4 times as long (at most 10 minutes). Not stretched while idle: a price alert is not idle work.
pub fn tick_wait() -> std::time::Duration {
    kagent_core::power::pace(kagent_core::power::Consumer::Markets, std::time::Duration::from_secs(TICK))
}
