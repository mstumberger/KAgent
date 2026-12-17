//! The rules of telling the owner (markets.md section 8), pure: at most N `now` alerts an hour with the rest folded, quiet hours that hold
//! everything, and mutes of a topic for a few hours. The state is kept between runs by the caller.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AlertState {
    /// When the `now` alerts of the last hour went out (unix seconds).
    pub sent: Vec<i64>,
    /// Events that were over the cap and wait to be told as one message.
    pub folded: Vec<String>,
    pub last_soon: i64,
    /// The local days (`YYYY-MM-DD`) the evening and the morning summaries were last made.
    pub evening_day: String,
    pub morning_day: String,
    /// Topic (a ticker or a tag) to the time its mute ends.
    pub mutes: BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Send,
    /// Over the cap: told with the others as one message.
    Fold,
    /// The quiet hours: kept for the morning summary.
    Hold,
    /// The owner muted its topic.
    Muted,
}

const HOUR: i64 = 3600;

fn prune(state: &mut AlertState, now: i64) {
    state.sent.retain(|t| now - t < HOUR);
    state.mutes.retain(|_, until| *until > now);
}

pub fn muted(state: &AlertState, topics: &[String], now: i64) -> bool {
    topics.iter().any(|t| state.mutes.get(t).is_some_and(|until| *until > now))
}

/// What happens to a `now` alert about `topics`. A mute comes before the quiet hours, so a muted topic is never held for the morning as an alert.
pub fn judge(state: &mut AlertState, topics: &[String], now: i64, quiet: bool, cap: u32) -> Verdict {
    prune(state, now);
    if muted(state, topics, now) {
        return Verdict::Muted;
    }
    if quiet {
        return Verdict::Hold;
    }
    if (state.sent.len() as u32) < cap {
        state.sent.push(now);
        Verdict::Send
    } else {
        Verdict::Fold
    }
}

/// Whether the folded alerts may go out as one message now (it counts as one alert of the hour).
pub fn flush(state: &mut AlertState, now: i64, quiet: bool, cap: u32) -> bool {
    prune(state, now);
    if state.folded.is_empty() || quiet || state.sent.len() as u32 >= cap {
        return false;
    }
    state.sent.push(now);
    true
}

pub fn mute(state: &mut AlertState, topics: &[String], now: i64, hours: u32) {
    for t in topics {
        state.mutes.insert(t.clone(), now + i64::from(hours) * HOUR);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Vec<String> {
        vec![s.to_string()]
    }

    #[test]
    fn three_an_hour_then_fold_and_the_hour_rolls() {
        let mut s = AlertState::default();
        let v: Vec<Verdict> = (0..5).map(|n| judge(&mut s, &t("BTC"), 1000 + n, false, 3)).collect();
        assert_eq!(v, [Verdict::Send, Verdict::Send, Verdict::Send, Verdict::Fold, Verdict::Fold]);
        s.folded = vec!["a".into(), "b".into()];
        assert!(!flush(&mut s, 2000, false, 3), "the hour is still full");
        assert!(flush(&mut s, 1000 + HOUR + 5, false, 3), "the first three have aged out");
        assert_eq!(s.sent.len(), 1, "the folded message counts as one");
        assert_eq!(judge(&mut s, &t("BTC"), 1000 + HOUR + 6, false, 3), Verdict::Send);
        let mut empty = AlertState::default();
        assert!(!flush(&mut empty, 5, false, 3), "nothing folded: nothing to tell");
    }

    #[test]
    fn quiet_hours_hold_everything_and_a_mute_comes_first() {
        let mut s = AlertState::default();
        assert_eq!(judge(&mut s, &t("BTC"), 10, true, 3), Verdict::Hold);
        assert!(s.sent.is_empty(), "a held alert uses none of the hour");
        assert!(!flush(&mut AlertState { folded: vec!["x".into()], ..Default::default() }, 10, true, 3), "folded ones wait too");
        mute(&mut s, &t("BTC"), 100, 4);
        assert_eq!(judge(&mut s, &t("BTC"), 200, false, 3), Verdict::Muted);
        assert_eq!(judge(&mut s, &t("BTC"), 200, true, 3), Verdict::Muted);
        assert_eq!(judge(&mut s, &t("ETH"), 200, false, 3), Verdict::Send);
        assert_eq!(judge(&mut s, &["ETH".to_string(), "BTC".to_string()], 300, false, 3), Verdict::Muted, "any muted topic");
        assert_eq!(judge(&mut s, &t("BTC"), 100 + 4 * HOUR, false, 3), Verdict::Send, "four hours later the mute is over");
        assert!(s.mutes.is_empty());
    }
}
