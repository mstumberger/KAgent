//! `settings.training` (training.md section 7). A protected key of the `settings` tool: the owner
//! changes it on the screen only.

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct TrainingSection {
    /// The teacher a new run starts with, a model ref; empty: the owner picks one per run.
    pub default_teacher: String,
    /// The night window, `HH:MM` each; equal values mean all day.
    pub window_from: String,
    pub window_to: String,
    /// The `cargo` of the validator; empty: found on `PATH`, in `~/.cargo/bin`, in the newest rustup toolchain.
    pub cargo: String,
    /// A sample is accepted only when clippy ran clean; off lets a machine without clippy accept on check and tests.
    pub require_clippy: bool,
    /// Seconds a build phase of the validator may take, and a test phase.
    pub compile_sec: u32,
    pub test_sec: u32,
    /// The memory and the number of processes a check may hold.
    pub memory_mb: u32,
    pub tasks_max: u32,
    /// The Python that makes the training environment.
    pub python: String,
    /// A file of the owner's code above this many KB is left out (training.md section 18.3).
    pub max_file_kb: u32,
    /// A dataset without a known licence may be used (training.md section 18.4).
    pub allow_unknown_licence: bool,
}

impl Default for TrainingSection {
    fn default() -> Self {
        Self { default_teacher: String::new(), window_from: "23:00".into(), window_to: "07:00".into(), cargo: String::new(), require_clippy: true, compile_sec: 180, test_sec: 30, memory_mb: 6144, tasks_max: 256, python: "python3".into(), max_file_kb: 64, allow_unknown_licence: false }
    }
}

/// `HH:MM` as minutes of the day.
pub fn parse_hhmm(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60 && text.trim().len() == 5).then_some(h * 60 + m)
}

impl TrainingSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: "training".into(), message };
        for (name, v) in [("windowFrom", &self.window_from), ("windowTo", &self.window_to)] {
            if parse_hhmm(v).is_none() {
                return Err(bad(format!("{name} is a time as HH:MM (24 hours), not \"{v}\"")));
            }
        }
        for (name, v, lo, hi) in [("compileSec", self.compile_sec, 10, 3600), ("testSec", self.test_sec, 2, 600), ("memoryMb", self.memory_mb, 512, 65536), ("tasksMax", self.tasks_max, 16, 4096), ("maxFileKb", self.max_file_kb, 4, 1024)] {
            if !(lo..=hi).contains(&v) {
                return Err(bad(format!("{name} is {lo} to {hi}, not {v}")));
            }
        }
        for (name, v) in [("cargo", &self.cargo), ("python", &self.python), ("defaultTeacher", &self.default_teacher)] {
            if v.len() > 4096 || v.contains('\0') || v.contains('\n') {
                return Err(bad(format!("{name} is not a plain text")));
            }
        }
        if self.python.trim().is_empty() {
            return Err(bad("python may not be empty".into()));
        }
        if !self.default_teacher.is_empty() && !self.default_teacher.contains("::") {
            return Err(bad("defaultTeacher is a model ref, <provider>::<model>".into()));
        }
        Ok(())
    }
}

impl Settings {
    /// The section as the module reads it (the defaults when it is missing or invalid).
    pub fn training_config(&self) -> TrainingSection {
        self.section::<TrainingSection>("training").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_defaults_are_the_night_window_and_a_strict_validator() {
        let s = TrainingSection::default();
        assert_eq!((s.window_from.as_str(), s.window_to.as_str(), s.require_clippy), ("23:00", "07:00", true));
        assert_eq!((s.max_file_kb, s.allow_unknown_licence), (64, false), "a file over 64 KB is left out, an unknown licence is refused");
        assert!(s.validate().is_ok());
    }

    #[test]
    fn times_and_limits_are_checked() {
        assert_eq!(parse_hhmm("23:00"), Some(1380));
        assert_eq!(parse_hhmm("7:00"), None);
        assert_eq!(parse_hhmm("24:00"), None);
        for bad in [TrainingSection { window_from: "late".into(), ..Default::default() }, TrainingSection { compile_sec: 1, ..Default::default() }, TrainingSection { tasks_max: 5000, ..Default::default() }, TrainingSection { default_teacher: "gpt".into(), ..Default::default() }, TrainingSection { python: " ".into(), ..Default::default() }, TrainingSection { max_file_kb: 3, ..Default::default() }, TrainingSection { max_file_kb: 1025, ..Default::default() }] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
        assert!(TrainingSection { default_teacher: "p::m".into(), ..Default::default() }.validate().is_ok());
        for kb in [4, 1024] {
            assert!(TrainingSection { max_file_kb: kb, ..Default::default() }.validate().is_ok(), "{kb}");
        }
        assert!(TrainingSection { max_file_kb: 2000, ..Default::default() }.validate().unwrap_err().to_string().contains("maxFileKb is 4 to 1024, not 2000"));
    }

    #[test]
    fn a_typo_in_the_section_fails_loudly() {
        let mut s = Settings::defaults();
        s.extra.insert("training".into(), json!({"windowFrom": "22:30"}));
        assert_eq!(s.training_config().window_from, "22:30");
        s.extra.insert("training".into(), json!({"maxFileKb": 128, "allowUnknownLicence": true}));
        assert_eq!((s.training_config().max_file_kb, s.training_config().allow_unknown_licence), (128, true));
        s.extra.insert("training".into(), json!({"windowFrm": "22:30"}));
        assert!(s.validate_sections().is_err());
    }
}
