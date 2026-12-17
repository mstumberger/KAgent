use chrono::NaiveDate;

use super::*;

const MIN: i64 = 60;

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, d).unwrap()
}

/// A clock: `now` in seconds and the local time at that moment, from a Monday 2026-11-30 at 08:00.
struct Clock {
    now: i64,
    local: NaiveDateTime,
}

impl Clock {
    fn at(d: u32, h: u32, m: u32) -> Self {
        Self { now: 1_000_000, local: day(d).and_hms_opt(h, m, 0).unwrap() }
    }

    fn advance(&mut self, secs: i64) {
        self.now += secs;
        self.local += Duration::seconds(secs);
    }
}

fn cfg() -> TrackerSection {
    TrackerSection { enabled: true, ..Default::default() }
}

/// Ticks every 5 seconds for `minutes`; the reminders that came, with the minute they came at.
fn run(b: &mut Breaks, c: &mut Clock, minutes: i64, active: bool, cfg: &TrackerSection, worked: i64) -> Vec<(i64, Reminder)> {
    let start = c.now;
    let mut out = Vec::new();
    for _ in 0..minutes * 12 {
        c.advance(5);
        for r in b.tick(c.now, c.local, active, cfg, &|| worked) {
            out.push(((c.now - start) / MIN, r));
        }
    }
    out
}

fn rules(r: &[(i64, Reminder)]) -> Vec<Rule> {
    r.iter().map(|(_, r)| r.rule).collect()
}

#[test]
fn stretch_comes_after_fifty_minutes_of_continuous_activity_and_not_before() {
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 8, 0));
    let mut cfg = cfg();
    cfg.breaks.eyes.on = false;
    let got = run(&mut b, &mut c, 49, true, &cfg, 0);
    assert!(got.is_empty(), "{got:?}");
    let got = run(&mut b, &mut c, 2, true, &cfg, 0);
    assert_eq!(rules(&got), [Rule::Stretch]);
    assert_eq!(got[0].1.text, "You have been at it for 50 minutes. Time to stretch.");
}

#[test]
fn five_minutes_away_start_the_stretch_over_and_a_short_walk_does_not() {
    let mut cfg = cfg();
    cfg.breaks.eyes.on = false;
    cfg.breaks.lunch = false;
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 8, 0));
    run(&mut b, &mut c, 40, true, &cfg, 0);
    run(&mut b, &mut c, 6, false, &cfg, 0);
    assert!(run(&mut b, &mut c, 45, true, &cfg, 0).is_empty(), "the 40 minutes before the break do not count");
    assert_eq!(rules(&run(&mut b, &mut c, 10, true, &cfg, 0)), [Rule::Stretch]);
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 8, 0));
    run(&mut b, &mut c, 40, true, &cfg, 0);
    run(&mut b, &mut c, 2, false, &cfg, 0);
    assert_eq!(rules(&run(&mut b, &mut c, 12, true, &cfg, 0)), [Rule::Stretch], "two minutes away is no break: the 40 minutes count");
}

#[test]
fn eyes_every_twenty_minutes_of_screen_time_and_only_then() {
    let mut cfg = cfg();
    cfg.breaks.stretch.on = false;
    cfg.breaks.lunch = false;
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 8, 0));
    let got = run(&mut b, &mut c, 41, true, &cfg, 0);
    assert_eq!(got.iter().map(|(m, _)| *m).collect::<Vec<_>>(), [20, 40]);
    assert!(got[0].1.text.contains("Look away"));
}

#[test]
fn lunch_from_noon_unless_a_break_of_twenty_minutes_was_had_since_eleven() {
    let mut cfg = cfg();
    cfg.breaks.stretch.on = false;
    cfg.breaks.eyes.on = false;
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 11, 40));
    assert!(run(&mut b, &mut c, 19, true, &cfg, 0).is_empty(), "before 12:00");
    let got = run(&mut b, &mut c, 2, true, &cfg, 0);
    assert_eq!(rules(&got), [Rule::Lunch]);
    assert!(got[0].1.text.contains("12:00"));
    // A break of 25 minutes at 11:30 is the lunch: nothing at noon.
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 11, 0));
    run(&mut b, &mut c, 30, true, &cfg, 0);
    run(&mut b, &mut c, 25, false, &cfg, 0);
    assert!(run(&mut b, &mut c, 90, true, &cfg, 0).is_empty());
    // A break of 10 minutes is not.
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 11, 0));
    run(&mut b, &mut c, 30, true, &cfg, 0);
    run(&mut b, &mut c, 10, false, &cfg, 0);
    assert_eq!(rules(&run(&mut b, &mut c, 40, true, &cfg, 0)), [Rule::Lunch]);
    // Never while he is away, and the next day it is a new day.
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 12, 30));
    assert!(run(&mut b, &mut c, 30, false, &cfg, 0).is_empty());
}

#[test]
fn the_end_of_the_day_says_the_hours_once_and_overtime_once() {
    let mut cfg = cfg();
    cfg.breaks.stretch.on = false;
    cfg.breaks.eyes.on = false;
    cfg.breaks.lunch = false;
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 16, 25));
    // The owner is gone at 16:30: the day is told from the clock, not from activity.
    let got = run(&mut b, &mut c, 15, false, &cfg, 7 * 3600 + 40 * 60);
    assert_eq!(rules(&got), [Rule::EndOfDay]);
    assert_eq!(got[0].1.text, "That is 7 h 40 min of work today.");
    assert!(run(&mut b, &mut c, 60, false, &cfg, 7 * 3600).is_empty(), "once a day");
    // A day with nothing recorded is not told, and a Saturday is no work day.
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 16, 25));
    assert!(run(&mut b, &mut c, 15, false, &cfg, 0).is_empty());
    let (mut b, mut c) = (Breaks::default(), Clock::at(28, 16, 25));
    assert!(run(&mut b, &mut c, 15, false, &cfg, 3600).is_empty());
    // Still at it 30 minutes past the end: one note.
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 16, 50));
    let got = run(&mut b, &mut c, 20, true, &cfg, 8 * 3600);
    assert_eq!(rules(&got), [Rule::EndOfDay, Rule::Overtime]);
    assert_eq!(got[1].1.text, "You are 30 minutes past the end of your day.");
    assert!(run(&mut b, &mut c, 120, true, &cfg, 8 * 3600).is_empty());
}

#[test]
fn each_rule_can_be_switched_off() {
    let mut cfg = cfg();
    cfg.breaks.stretch.on = false;
    cfg.breaks.eyes.on = false;
    cfg.breaks.lunch = false;
    cfg.breaks.end_of_day = false;
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 11, 0));
    assert!(run(&mut b, &mut c, 400, true, &cfg, 3600).is_empty());
}

#[test]
fn a_rule_is_not_said_more_than_once_in_thirty_minutes() {
    let mut cfg = cfg();
    cfg.breaks.eyes.on = false;
    cfg.breaks.lunch = false;
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 8, 0));
    let got = run(&mut b, &mut c, 142, true, &cfg, 0);
    // The activity never stops, so it is due all the time: at 50 minutes, then every 30 minutes (and never closer).
    assert_eq!(got.iter().map(|(m, _)| *m).collect::<Vec<_>>(), [50, 80, 110, 140]);
}

#[test]
fn snooze_says_it_again_in_ten_minutes_and_three_in_a_row_turn_it_off_for_the_day() {
    let mut cfg = cfg();
    cfg.breaks.eyes.on = false;
    cfg.breaks.lunch = false;
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 8, 0));
    run(&mut b, &mut c, 50, true, &cfg, 0);
    b.reply(Rule::Stretch, Reply::Snooze, c.now, day(30));
    let got = run(&mut b, &mut c, 12, true, &cfg, 0);
    assert_eq!(got.iter().map(|(m, _)| *m).collect::<Vec<_>>(), [10], "again after the ten minutes of the snooze, not the thirty");
    b.reply(Rule::Stretch, Reply::Snooze, c.now, day(30));
    run(&mut b, &mut c, 12, true, &cfg, 0);
    b.reply(Rule::Stretch, Reply::Snooze, c.now, day(30));
    assert!(run(&mut b, &mut c, 120, true, &cfg, 0).is_empty(), "the third snooze in a row: off for the day");
    // Tomorrow it is on again.
    let mut tomorrow = Clock { now: c.now + 86_400, local: c.local + Duration::days(1) };
    assert!(!run(&mut b, &mut tomorrow, 60, true, &cfg, 0).is_empty());
}

#[test]
fn done_starts_the_stretch_over_and_resets_the_snoozes_and_not_now_waits_thirty_minutes() {
    let mut cfg = cfg();
    cfg.breaks.eyes.on = false;
    cfg.breaks.lunch = false;
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 8, 0));
    run(&mut b, &mut c, 50, true, &cfg, 0);
    b.reply(Rule::Stretch, Reply::Snooze, c.now, day(30));
    b.reply(Rule::Stretch, Reply::Snooze, c.now, day(30));
    b.reply(Rule::Stretch, Reply::Done, c.now, day(30));
    assert_eq!(b.stretch_secs(), 0);
    b.reply(Rule::Stretch, Reply::Snooze, c.now, day(30));
    b.reply(Rule::Stretch, Reply::Snooze, c.now, day(30));
    let got = run(&mut b, &mut c, 70, true, &cfg, 0);
    assert!(!got.is_empty(), "two snoozes after a Done are not three in a row: {got:?}");
    let (mut b, mut c) = (Breaks::default(), Clock::at(30, 8, 0));
    run(&mut b, &mut c, 50, true, &cfg, 0);
    b.reply(Rule::Stretch, Reply::NotNow, c.now, day(30));
    assert!(run(&mut b, &mut c, 29, true, &cfg, 0).is_empty());
    assert_eq!(run(&mut b, &mut c, 3, true, &cfg, 0).len(), 1);
}

#[test]
fn the_words_of_the_rules_and_replies_round_trip() {
    for r in [Rule::Stretch, Rule::Lunch, Rule::Eyes, Rule::EndOfDay, Rule::Overtime] {
        assert_eq!(Rule::parse(r.word()), Some(r));
    }
    assert_eq!(Rule::parse("nap"), None);
    assert_eq!((Reply::parse("done"), Reply::parse("snooze"), Reply::parse("notnow"), Reply::parse("later")), (Some(Reply::Done), Some(Reply::Snooze), Some(Reply::NotNow), None));
}
