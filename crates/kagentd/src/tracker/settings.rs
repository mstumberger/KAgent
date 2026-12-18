//! `settings.tracker` (time-tracker.md sections 2 to 7, config.md). The whole section is a protected key of the `settings` tool: the
//! owner changes it on the screen only, and the agent cannot read it either.

use chrono::NaiveTime;
use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// Password managers.
pub fn default_exclude_apps() -> Vec<String> {
    strings(&["keepassxc", "keepass", "bitwarden", "1password", "lastpass", "enpass", "dashlane", "proton pass", "seahorse"])
}

/// Private browser windows, banking and health words.
pub fn default_exclude_titles() -> Vec<String> {
    strings(&["private browsing", "incognito", "inprivate", "(private)", "banking", "e-banka", "paypal", "iban", "health", "zdravj", "medical", "patient", "pharmacy", "lekarna"])
}

/// A break rule: on or off, and its minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BreakRule {
    pub on: bool,
    pub min: u32,
}

/// The switching question (time-tracker.md section 6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct SwitchSection {
    pub ask: bool,
    /// The evidence must point at another ticket for this many minutes (1..=60).
    pub after_min: u32,
    /// At most one question per this many minutes (1..=240).
    pub every_min: u32,
    /// Never spoken, a notice and a desktop notification only (the default: the platform cannot tell whether the screen is shared).
    pub notification_only: bool,
    pub spoken: bool,
}

impl Default for SwitchSection {
    fn default() -> Self {
        Self { ask: true, after_min: 5, every_min: 15, notification_only: true, spoken: false }
    }
}

/// The breaks (time-tracker.md section 7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct BreaksSection {
    pub stretch: BreakRule,
    pub eyes: BreakRule,
    pub lunch: bool,
    /// `HH:MM`.
    pub lunch_from: String,
    pub end_of_day: bool,
    /// Spoken as well as a notice (through a live voice session or the text-to-speech provider).
    pub spoken: bool,
}

impl Default for BreaksSection {
    fn default() -> Self {
        Self { stretch: BreakRule { on: true, min: 50 }, eyes: BreakRule { on: true, min: 20 }, lunch: true, lunch_from: "12:00".into(), end_of_day: true, spoken: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct TrackerSection {
    /// Off until the owner switches it on, on the screen.
    pub enabled: bool,
    /// Raw activities older than this many days are deleted; 0 keeps them (0..=3650).
    pub keep_days: u32,
    /// Seconds between two samples (2..=60).
    pub sample_sec: u32,
    /// Minutes without input after which the running activity is closed (1..=120).
    pub idle_min: u32,
    /// A stored title is cut to this many characters (20..=300).
    pub title_max: u32,
    /// 1 Monday to 7 Sunday.
    pub work_days: Vec<u8>,
    /// `HH:MM`.
    pub work_start: String,
    pub work_end: String,
    pub work_folders: Vec<String>,
    pub include_apps: Vec<String>,
    pub exclude_apps: Vec<String>,
    pub exclude_titles: Vec<String>,
    /// A gap longer than this many minutes ends a block (1..=120).
    pub block_gap_min: u32,
    /// Other work shorter than this many minutes is no block (0..=30).
    pub min_block_min: u32,
    pub switch: SwitchSection,
    pub breaks: BreaksSection,
    /// The collectors of other tools' evidence, all off (time-tracker.md section 11).
    pub evidence: super::evidence::settings::EvidenceSection,
    /// The Jira backend (time-tracker.md section 12.3).
    pub jira: super::jira::config::JiraSection,
    /// The day files of the Time view (section 12.4).
    pub worklog: super::jira::config::WorklogSection,
}

impl Default for TrackerSection {
    fn default() -> Self {
        Self {
            enabled: false,
            keep_days: 90,
            sample_sec: 5,
            idle_min: 5,
            title_max: 120,
            work_days: vec![1, 2, 3, 4, 5],
            work_start: "08:00".into(),
            work_end: "16:30".into(),
            work_folders: Vec::new(),
            include_apps: Vec::new(),
            exclude_apps: default_exclude_apps(),
            exclude_titles: default_exclude_titles(),
            block_gap_min: 10,
            min_block_min: 2,
            switch: SwitchSection::default(),
            breaks: BreaksSection::default(),
            evidence: Default::default(),
            jira: Default::default(),
            worklog: Default::default(),
        }
    }
}

/// `HH:MM` as a time.
pub fn clock(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()
}

fn range(name: &str, value: u32, low: u32, high: u32) -> Result<(), String> {
    if (low..=high).contains(&value) {
        Ok(())
    } else {
        Err(format!("{name} must be between {low} and {high}, not {value}"))
    }
}

impl TrackerSection {
    /// A value outside its range makes the settings file invalid.
    pub fn validate(&self) -> Result<(), SectionError> {
        self.check().map_err(|message| SectionError::Invalid { key: "tracker".into(), message })
    }

    fn check(&self) -> Result<(), String> {
        range("keepDays", self.keep_days, 0, 3650)?;
        range("sampleSec", self.sample_sec, 2, 60)?;
        range("idleMin", self.idle_min, 1, 120)?;
        range("titleMax", self.title_max, 20, 300)?;
        range("blockGapMin", self.block_gap_min, 1, 120)?;
        range("minBlockMin", self.min_block_min, 0, 30)?;
        range("switch.afterMin", self.switch.after_min, 1, 60)?;
        range("switch.everyMin", self.switch.every_min, 1, 240)?;
        range("breaks.stretch.min", self.breaks.stretch.min, 5, 240)?;
        range("breaks.eyes.min", self.breaks.eyes.min, 5, 120)?;
        self.evidence.check()?;
        self.jira.check()?;
        self.worklog.check()?;
        let (Some(start), Some(end)) = (clock(&self.work_start), clock(&self.work_end)) else {
            return Err("workStart and workEnd are times like 08:00".into());
        };
        if start >= end {
            return Err("workStart must be before workEnd".into());
        }
        if clock(&self.breaks.lunch_from).is_none() {
            return Err("breaks.lunchFrom is a time like 12:00".into());
        }
        if self.work_days.iter().any(|d| !(1..=7).contains(d)) {
            return Err("workDays are numbers from 1 (Monday) to 7 (Sunday)".into());
        }
        if self.work_folders.len() > 50 || self.include_apps.len() > 100 || self.exclude_apps.len() > 200 || self.exclude_titles.len() > 200 {
            return Err("too many entries in a list (50 folders, 100 included applications, 200 exclusions)".into());
        }
        if self.work_folders.iter().any(|f| f.trim().is_empty() || !(f.starts_with('/') || f.starts_with("~/") || f == "~")) {
            return Err("a work folder is an absolute path or starts with ~/".into());
        }
        Ok(())
    }
}

impl Settings {
    /// The section as the tracker reads it (the defaults when it is missing or invalid).
    pub fn tracker_config(&self) -> TrackerSection {
        self.section::<TrackerSection>("tracker").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn it_is_off_and_keeps_ninety_days_by_default() {
        let c = Settings::defaults().tracker_config();
        assert!(!c.enabled, "off by default");
        assert_eq!((c.keep_days, c.sample_sec, c.idle_min), (90, 5, 5));
        assert!(c.switch.notification_only && !c.switch.spoken && !c.breaks.spoken, "nothing is spoken until the owner says so");
        assert!(c.exclude_apps.iter().any(|a| a == "keepassxc") && c.exclude_titles.iter().any(|t| t == "incognito"));
        assert!(!c.jira.logging, "logging to Jira is off until the owner switches it on");
        assert_eq!((c.jira.day_cap_min, c.worklog.review_at.as_str()), (960, "16:00"));
    }

    #[test]
    fn a_value_outside_its_range_or_a_typo_is_refused() {
        let mut s = Settings::defaults();
        for patch in [
            json!({"tracker": {"keepDays": 4000}}),
            json!({"tracker": {"sampleSec": 1}}),
            json!({"tracker": {"workStart": "17:00", "workEnd": "09:00"}}),
            json!({"tracker": {"workStart": "25:00"}}),
            json!({"tracker": {"workDays": [0]}}),
            json!({"tracker": {"workFolders": ["relative/dir"]}}),
            json!({"tracker": {"enabeld": true}}),
            json!({"tracker": {"switch": {"afterMin": 0}}}),
            json!({"tracker": {"breaks": {"stretch": {"on": true, "min": 1}}}}),
            json!({"tracker": {"breaks": {"lunchFrom": "noon"}}}),
            json!({"tracker": {"jira": {"dayCapMin": 30}}}),
            json!({"tracker": {"jira": {"logging": "yes"}}}),
            json!({"tracker": {"jira": {"loging": true}}}),
            json!({"tracker": {"worklog": {"reviewAt": "4 pm"}}}),
            json!({"tracker": 5}),
        ] {
            assert!(s.patch(patch.clone()).is_err(), "{patch}");
        }
        assert_eq!(s, Settings::defaults());
        s.patch(json!({"tracker": {"enabled": true, "keepDays": 0, "workFolders": ["~/CyberGrid", "/srv/work"]}})).unwrap();
        let c = s.tracker_config();
        assert!(c.enabled && c.keep_days == 0 && c.work_folders.len() == 2);
        s.patch(json!({"tracker": {"jira": {"logging": true, "dayCapMin": 600}, "worklog": {"reviewAt": ""}}})).unwrap();
        let c = s.tracker_config();
        assert!(c.jira.logging && c.jira.day_cap_min == 600 && c.worklog.review_at.is_empty(), "the owner's screen sets them; empty is no notice");
    }
}
