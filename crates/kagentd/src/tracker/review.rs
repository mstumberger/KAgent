//! The review notice (time-tracker.md section 13.6): at `worklog.reviewAt` on a work day, while the tracker is on, once a day. It only opens
//! the Time view on that day: the notice's one button names a view of the window, never a route, and nothing here talks to Jira.

use chrono::{Datelike, NaiveDate, NaiveDateTime};

use super::settings::{clock, TrackerSection};

#[derive(Default)]
pub struct Review {
    last: Option<NaiveDate>,
}

impl Review {
    /// The day to review when the notice is due at `local`, once a day.
    pub fn due(&mut self, local: NaiveDateTime, cfg: &TrackerSection) -> Option<NaiveDate> {
        let at = clock(&cfg.worklog.review_at)?;
        let day = local.date();
        let work_day = cfg.work_days.contains(&(day.weekday().number_from_monday() as u8));
        if !cfg.enabled || !work_day || local.time() < at || self.last == Some(day) {
            return None;
        }
        self.last = Some(day);
        Some(day)
    }
}
