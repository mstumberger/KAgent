//! The breaks (time-tracker.md section 7): stretch, lunch, eyes and the end of the day, by the clock and by the activity measured. A pure
//! state machine over a clock the caller passes: it sends nothing, and the tests move time by hand.

use std::collections::HashMap;

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};

use super::settings::{clock, TrackerSection};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rule {
    Stretch,
    Lunch,
    Eyes,
    EndOfDay,
    /// Work goes on 30 minutes past the end of the day.
    Overtime,
}

impl Rule {
    pub fn word(self) -> &'static str {
        match self {
            Self::Stretch => "stretch",
            Self::Lunch => "lunch",
            Self::Eyes => "eyes",
            Self::EndOfDay => "endofday",
            Self::Overtime => "overtime",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        [Self::Stretch, Self::Lunch, Self::Eyes, Self::EndOfDay, Self::Overtime].into_iter().find(|r| r.word() == word)
    }
}

/// What the owner answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Done,
    Snooze,
    NotNow,
}

impl Reply {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "done" => Some(Self::Done),
            "snooze" => Some(Self::Snooze),
            "notnow" => Some(Self::NotNow),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub rule: Rule,
    pub text: String,
}

/// A rule is not said again for this long, answered or not.
const REPEAT_SECS: i64 = 30 * 60;
/// A snooze.
const SNOOZE_SECS: i64 = 10 * 60;
/// This long away (idle or locked) starts the stretch and the eyes over.
const AWAY_RESETS: i64 = 5 * 60;
/// A tick counts for at most this much activity (a tick after a gap does not count the gap).
const MAX_STEP: i64 = 30;

#[derive(Debug, Default)]
pub struct Breaks {
    last_tick: Option<i64>,
    last_active: Option<(i64, NaiveDateTime)>,
    stretch_secs: i64,
    eyes_secs: i64,
    fired: HashMap<Rule, i64>,
    snoozed_until: HashMap<Rule, i64>,
    streak: HashMap<Rule, u32>,
    off_on: HashMap<Rule, NaiveDate>,
    lunch_taken: Option<NaiveDate>,
    said_on: HashMap<Rule, NaiveDate>,
}

fn hours_text(secs: i64) -> String {
    let m = secs / 60;
    format!("{} h {:02} min", m / 60, m % 60)
}

impl Breaks {
    fn allowed(&self, rule: Rule, now: i64, today: NaiveDate) -> bool {
        // Eyes spaces itself by its own minutes (its counter starts over when it is said).
        let wait = if rule == Rule::Eyes { 0 } else { REPEAT_SECS };
        self.off_on.get(&rule) != Some(&today) && self.snoozed_until.get(&rule).is_none_or(|t| now >= *t) && self.fired.get(&rule).is_none_or(|t| now - t >= wait)
    }

    fn fire(&mut self, rule: Rule, now: i64, text: String, out: &mut Vec<Reminder>) {
        self.fired.insert(rule, now);
        out.push(Reminder { rule, text });
    }

    /// A tick. `active`: the owner is at the machine and recorded. `worked` says how many seconds of work the day has (asked only when needed).
    pub fn tick(&mut self, now: i64, local: NaiveDateTime, active: bool, cfg: &TrackerSection, worked: &dyn Fn() -> i64) -> Vec<Reminder> {
        let today = local.date();
        let step = self.last_tick.map_or(0, |t| (now - t).clamp(0, MAX_STEP));
        self.last_tick = Some(now);
        let b = &cfg.breaks;
        let mut out = Vec::new();
        if active {
            if let Some((then, then_local)) = self.last_active {
                let away = now - then;
                if away >= AWAY_RESETS {
                    self.stretch_secs = 0;
                    self.eyes_secs = 0;
                }
                // A break of 20 minutes or more after 11:00 is the lunch.
                let from = then_local.max(today.and_time(NaiveTime::from_hms_opt(11, 0, 0).unwrap_or_default()));
                if local - from >= Duration::minutes(20) && then_local.date() == today {
                    self.lunch_taken = Some(today);
                }
            }
            self.last_active = Some((now, local));
            self.stretch_secs += step;
            self.eyes_secs += step;
        }
        if active && b.stretch.on && self.stretch_secs >= i64::from(b.stretch.min) * 60 && self.allowed(Rule::Stretch, now, today) {
            let minutes = self.stretch_secs / 60;
            self.fire(Rule::Stretch, now, format!("You have been at it for {minutes} minutes. Time to stretch."), &mut out);
        }
        if active && b.eyes.on && self.eyes_secs >= i64::from(b.eyes.min) * 60 && self.allowed(Rule::Eyes, now, today) {
            self.eyes_secs = 0;
            self.fire(Rule::Eyes, now, "Look away from the screen for twenty seconds.".into(), &mut out);
        }
        if let Some(from) = clock(&b.lunch_from) {
            if active && b.lunch && local.time() >= from && self.lunch_taken != Some(today) && self.allowed(Rule::Lunch, now, today) {
                self.fire(Rule::Lunch, now, format!("It is past {} and you have not had a break. Lunch?", b.lunch_from), &mut out);
            }
        }
        if let Some(end) = clock(&cfg.work_end) {
            let work_day = cfg.work_days.contains(&(local.weekday().number_from_monday() as u8));
            if b.end_of_day && work_day && local.time() >= end && self.said_on.get(&Rule::EndOfDay) != Some(&today) && self.allowed(Rule::EndOfDay, now, today) {
                let secs = worked();
                if secs > 0 {
                    self.said_on.insert(Rule::EndOfDay, today);
                    self.fire(Rule::EndOfDay, now, format!("That is {} of work today.", hours_text(secs)), &mut out);
                }
            }
            let late = end + Duration::minutes(30);
            if active && b.end_of_day && work_day && local.time() >= late && self.said_on.get(&Rule::Overtime) != Some(&today) && self.allowed(Rule::Overtime, now, today) {
                self.said_on.insert(Rule::Overtime, today);
                self.fire(Rule::Overtime, now, "You are 30 minutes past the end of your day.".into(), &mut out);
            }
        }
        out
    }

    /// The owner's answer to a reminder. Done does what it says (a stretch starts over, lunch is had); Snooze says it again in ten minutes,
    /// and three in a row turn the rule off for the day; Not now is let go for 30 minutes.
    pub fn reply(&mut self, rule: Rule, reply: Reply, now: i64, today: NaiveDate) {
        match reply {
            Reply::Done => {
                self.streak.remove(&rule);
                match rule {
                    Rule::Stretch => self.stretch_secs = 0,
                    Rule::Eyes => self.eyes_secs = 0,
                    Rule::Lunch => self.lunch_taken = Some(today),
                    Rule::EndOfDay | Rule::Overtime => {}
                }
            }
            Reply::Snooze => {
                let n = self.streak.entry(rule).or_insert(0);
                *n += 1;
                if *n >= 3 {
                    self.off_on.insert(rule, today);
                    self.streak.remove(&rule);
                } else {
                    self.snoozed_until.insert(rule, now + SNOOZE_SECS);
                    self.fired.remove(&rule);
                    self.said_on.remove(&rule);
                }
            }
            Reply::NotNow => {
                self.fired.insert(rule, now);
            }
        }
    }

    #[cfg(test)]
    pub fn stretch_secs(&self) -> i64 {
        self.stretch_secs
    }
}

#[cfg(test)]
mod tests;
