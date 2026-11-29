//! Sharing the card (training.md section 10): when a run may train, and when it must give the card back. Pure: the clock, the models
//! that are loaded and the free memory are given.

use chrono::{DateTime, Local, Timelike};

use super::settings::parse_hhmm;
use super::types::{Pause, When};

/// What the gate looks at.
pub struct Look<'a> {
    pub when: When,
    pub now: DateTime<Local>,
    pub window: (&'a str, &'a str),
    /// Models loaded in the local runtime now (chat, voice, the screen watch: none of them may be using the card).
    pub loaded: &'a [String],
    /// The card's memory: total and free, in MB; none when no card was found.
    pub vram: Option<(u64, u64)>,
    /// What the run needs free to start; 0 while it already holds the card.
    pub need_mb: u64,
}

/// Whether `now` is inside the window `from`..`to` (a window that wraps midnight is inside from `from` and before `to`; equal means all day).
pub fn in_window(now: DateTime<Local>, from: &str, to: &str) -> bool {
    let (Some(f), Some(t)) = (parse_hhmm(from), parse_hhmm(to)) else { return true };
    let m = now.hour() * 60 + now.minute();
    match f.cmp(&t) {
        std::cmp::Ordering::Equal => true,
        std::cmp::Ordering::Less => (f..t).contains(&m),
        std::cmp::Ordering::Greater => m >= f || m < t,
    }
}

/// Why the run may not use the card now; none when it may.
pub fn closed(look: &Look) -> Option<Pause> {
    if look.when == When::Window && !in_window(look.now, look.window.0, look.window.1) {
        return Some(Pause::new("window", format!("waiting for the night window ({} to {})", look.window.0, look.window.1)));
    }
    if !look.loaded.is_empty() {
        return Some(Pause::new("card", format!("a local model is loaded ({}): the card is in use", look.loaded.join(", "))));
    }
    match look.vram {
        None if look.need_mb > 0 => Some(Pause::new("card", "no graphics card was found")),
        Some((_, free)) if free < look.need_mb => Some(Pause::new("card", format!("the card has {free} MB free and the run needs {} MB", look.need_mb))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, 29, h, m, 0).unwrap()
    }

    fn look<'a>(when: When, now: DateTime<Local>, loaded: &'a [String], vram: Option<(u64, u64)>, need: u64) -> Look<'a> {
        Look { when, now, window: ("23:00", "07:00"), loaded, vram, need_mb: need }
    }

    #[test]
    fn a_window_that_wraps_midnight_is_inside_from_the_evening_to_the_morning() {
        for (h, m, inside) in [(22, 59, false), (23, 0, true), (3, 30, true), (6, 59, true), (7, 0, false), (12, 0, false)] {
            assert_eq!(in_window(at(h, m), "23:00", "07:00"), inside, "{h}:{m}");
        }
        assert!(in_window(at(12, 0), "09:00", "09:00"), "equal means all day");
        assert!(in_window(at(10, 0), "09:00", "17:00") && !in_window(at(18, 0), "09:00", "17:00"));
        assert!(in_window(at(1, 0), "bad", "07:00"), "an unreadable window never holds a run back for ever");
    }

    #[test]
    fn the_gate_wants_the_night_or_now_and_a_card_nothing_else_holds() {
        let none: Vec<String> = Vec::new();
        let busy = vec!["qwen3:8b".to_string()];
        let free = Some((12288, 11000));
        assert!(closed(&look(When::Window, at(23, 30), &none, free, 8000)).is_none(), "inside the window, free");
        assert_eq!(closed(&look(When::Window, at(14, 0), &none, free, 8000)).unwrap().kind, "window");
        assert!(closed(&look(When::Now, at(14, 0), &none, free, 8000)).is_none(), "now overrides the window");
        let p = closed(&look(When::Now, at(14, 0), &busy, free, 8000)).unwrap();
        assert_eq!(p.kind, "card");
        assert!(p.message.contains("qwen3:8b") && p.is_automatic());
        assert_eq!(closed(&look(When::Now, at(14, 0), &busy, free, 0)).unwrap().kind, "card", "a model loaded while training also closes it");
        assert!(closed(&look(When::Now, at(14, 0), &none, Some((12288, 3000)), 8000)).unwrap().message.contains("3000 MB free"));
        assert!(closed(&look(When::Now, at(14, 0), &none, Some((12288, 3000)), 0)).is_none(), "the memory is not asked while the run holds the card");
        assert!(closed(&look(When::Now, at(14, 0), &none, None, 8000)).unwrap().message.contains("no graphics card"));
    }
}
