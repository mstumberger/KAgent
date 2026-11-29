//! Telling the owner (markets.md section 8): `now` alerts with the cap, the folding, the quiet hours and the mutes; the digest of `soon` events
//! every 2 hours in the day; the evening and morning summaries. The rules are `alert.rs`; this is the part that reads the store and speaks.

use chrono::Timelike;

use super::alert::{flush, judge, mute, AlertState, Verdict};
use super::port::MarketsPort;
use super::settings::{Channels, MarketsSection};
use super::types::{Event, Urgency};
use super::{texts, Markets};

const DAY: i64 = 86_400;
const SOON_EVERY: i64 = 2 * 3600;
/// The own morning summary comes this long after the quiet hours end, so the morning report of the calendar (which carries the block) is first.
const MORNING_AFTER_QUIET: u32 = 90;

impl Markets {
    pub fn alert_state(&self) -> AlertState {
        self.store.meta("alerts").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
    }

    fn save_alert_state(&self, s: &AlertState) {
        if let Ok(v) = serde_json::to_string(s) {
            let _ = self.store.set_meta("alerts", &v);
        }
    }

    fn minute_of_day(&self, ts: i64) -> u32 {
        let l = self.clock.local(ts);
        l.hour() * 60 + l.minute()
    }

    pub fn quiet_at(&self, cfg: &MarketsSection, ts: i64) -> bool {
        crate::watch::in_quiet(crate::watch::parse_quiet(&cfg.quiet_hours), self.minute_of_day(ts))
    }

    fn day_of_local(&self, ts: i64) -> String {
        self.clock.local(ts).date().to_string()
    }

    async fn send(&self, ch: Channels, title: &str, text: &str) -> Vec<String> {
        let Some(env) = self.env.get() else { return Vec::new() };
        let mut told = Vec::new();
        if ch.telegram && env.telegram_text(text).await {
            told.push("telegram".to_string());
        }
        if ch.desktop {
            env.desktop(title, text).await;
            told.push("desktop".to_string());
        }
        told
    }

    /// One `now` alert on its channels.
    async fn send_alert(&self, cfg: &MarketsSection, e: &Event) -> Vec<String> {
        let Some(env) = self.env.get() else { return Vec::new() };
        let ch = cfg.channels.now;
        let text = texts::alert(e);
        let mut told = Vec::new();
        if ch.telegram && env.telegram_event(&e.id, &text).await {
            told.push("telegram".to_string());
        }
        if ch.desktop {
            env.desktop("Market alert", &text).await;
            told.push("desktop".to_string());
        }
        if cfg.spoken_alerts && env.say(&texts::spoken(e)).await {
            told.push("spoken".to_string());
        }
        told
    }

    /// One pass of telling: alerts, the digest of the day, the summaries. Does nothing while the feature is off.
    pub async fn announce(&self) {
        let cfg = self.config();
        if !cfg.enabled || self.env.get().is_none() {
            return;
        }
        let now = self.clock.now();
        let quiet = self.quiet_at(&cfg, now);
        let mut st = self.alert_state();
        let mut recent = self.store.events_since(now - DAY, 500);
        recent.reverse();
        // `now` alerts, oldest first.
        for e in recent.iter_mut().filter(|e| e.urgency == Urgency::Now && e.alerted.is_none() && !e.held && !e.told.iter().any(|t| t == "backlog")) {
            let topics: Vec<String> = e.assets.iter().chain(e.tags.iter()).cloned().collect();
            match judge(&mut st, &topics, now, quiet, cfg.max_now_per_hour) {
                Verdict::Send => {
                    e.told = self.send_alert(&cfg, e).await;
                    e.alerted = Some(now);
                }
                Verdict::Fold => {
                    e.alerted = Some(now);
                    e.told.push("folded".into());
                    st.folded.push(e.id.clone());
                }
                Verdict::Hold => e.held = true,
                Verdict::Muted => {
                    e.urgency = Urgency::Digest;
                    e.rule = "muted".into();
                    e.why = "you muted this topic for a while; it goes to the summaries".into();
                }
            }
            let _ = self.store.save_event(e);
        }
        if flush(&mut st, now, quiet, cfg.max_now_per_hour) {
            let events: Vec<Event> = st.folded.iter().filter_map(|id| self.store.event(id)).collect();
            st.folded.clear();
            if !events.is_empty() {
                self.send(cfg.channels.now, "Market alerts", &texts::folded(&events)).await;
            }
        }
        // The digest of `soon` events: every 2 hours, never in the quiet hours.
        if st.last_soon == 0 {
            st.last_soon = now;
        } else if !quiet && now - st.last_soon >= SOON_EVERY {
            let pending: Vec<Event> = recent.iter().filter(|e| e.urgency == Urgency::Soon && e.alerted.is_none() && !e.told.iter().any(|t| t == "soon" || t == "backlog")).cloned().collect();
            st.last_soon = now;
            if !pending.is_empty() {
                self.send(cfg.channels.soon, "Market update", &texts::digest("Market update:", &pending, &[], 0)).await;
                for mut e in pending {
                    e.told.push("soon".into());
                    let _ = self.store.save_event(&e);
                }
            }
        }
        // The summaries.
        let local = self.clock.local(now);
        let today = local.date().to_string();
        if !quiet && st.evening_day != today && chrono::NaiveTime::parse_from_str(&cfg.evening_at, "%H:%M").is_ok_and(|t| local.time() >= t) {
            st.evening_day = today.clone();
            let day: Vec<Event> = recent.iter().filter(|e| matches!(e.urgency, Urgency::Soon | Urgency::Digest) || e.alerted.is_some()).filter(|e| !e.told.iter().any(|t| t == "evening") && self.day_of_local(e.last_ts) == today).cloned().collect();
            let text = texts::digest("Markets today:", &day, &self.move_lines(), 0);
            self.send(cfg.channels.digest, "Markets today", &text).await;
            for mut e in day {
                e.told.push("evening".into());
                let _ = self.store.save_event(&e);
            }
        }
        let quiet_end = crate::watch::parse_quiet(&cfg.quiet_hours).map(|(_, b)| b).unwrap_or(7 * 60);
        if !quiet && st.morning_day != today && self.minute_of_day(now) >= quiet_end + MORNING_AFTER_QUIET && self.minute_of_day(now) < 12 * 60 {
            drop(recent);
            self.save_alert_state(&st);
            if let Some(text) = self.morning_text(&cfg, now, &mut st) {
                self.send(cfg.channels.digest, "Markets this morning", &text).await;
            }
        }
        self.save_alert_state(&st);
    }

    /// The watchlist's changes in one line.
    fn move_lines(&self) -> Vec<String> {
        let rows: Vec<String> = self.rows().iter().filter(|r| r.price.is_some()).map(texts::row_line).collect();
        if rows.is_empty() { Vec::new() } else { vec![format!("Watchlist: {}.", rows.join("; "))] }
    }

    /// The summary of what came in since the last one, held alerts included; the events are marked told. `None` when there is nothing.
    fn morning_text(&self, cfg: &MarketsSection, now: i64, st: &mut AlertState) -> Option<String> {
        let today = self.day_of_local(now);
        st.morning_day = today;
        let mut events: Vec<Event> = self.store.events_since(now - DAY, 500).into_iter().filter(|e| e.urgency != Urgency::Drop && !e.told.iter().any(|t| t == "morning")).collect();
        events.retain(|e| matches!(e.urgency, Urgency::Soon | Urgency::Digest) || e.held || e.alerted.is_some());
        events.reverse();
        if events.is_empty() {
            return None;
        }
        let held = events.iter().filter(|e| e.held).count();
        let text = texts::digest("Markets, since yesterday:", &events, &self.move_lines(), held);
        for mut e in events {
            e.told.push("morning".into());
            let _ = self.store.save_event(&e);
        }
        let _ = cfg;
        Some(text)
    }

    /// The block for the morning report of the calendar (calendar.md section 6): `None` while the feature is off or nothing came in.
    pub fn morning_block(&self) -> Option<String> {
        let cfg = self.config();
        if !cfg.enabled {
            return None;
        }
        let mut st = self.alert_state();
        let now = self.clock.now();
        if st.morning_day == self.day_of_local(now) {
            return None;
        }
        let text = self.morning_text(&cfg, now, &mut st);
        self.save_alert_state(&st);
        text
    }

    /// "Mute this for 4 h", and the tool's own: the topics of an event for `hours`.
    pub fn mute_event(&self, id: &str, hours: u32) -> Option<String> {
        let e = self.store.event(id)?;
        let topics: Vec<String> = e.assets.iter().chain(e.tags.iter()).cloned().collect();
        if topics.is_empty() {
            return Some(texts::seal_plain("There is nothing to mute: the event names no asset or topic.", "your request"));
        }
        let mut st = self.alert_state();
        mute(&mut st, &topics, self.clock.now(), hours);
        self.save_alert_state(&st);
        Some(texts::seal_plain(&format!("Muted for {hours} hours: {}. Their alerts go to the summaries meanwhile.", topics.join(", ")), "your button"))
    }
}

impl MarketsPort for Markets {
    fn watchlist_text(&self) -> String {
        if !self.config().enabled {
            return texts::off();
        }
        texts::watchlist(&self.rows())
    }

    fn events_text(&self) -> String {
        if !self.config().enabled {
            return texts::off();
        }
        texts::events(&self.store.events_since(self.clock.now() - 2 * DAY, 15))
    }

    fn details(&self, id: &str) -> Option<String> {
        self.store.event(id).map(|e| texts::details(&e))
    }

    fn mute(&self, id: &str, hours: u32) -> Option<String> {
        self.mute_event(id, hours)
    }
}
