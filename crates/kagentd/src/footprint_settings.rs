//! `settings.footprint` (docs/specs/footprint.md section 7.1): the caps of the growth sweep, the keep-alive of local models and the
//! battery switch. Every key is a PROTECTED key of the `settings` tool: a cap of the agent's choosing could wipe a cache, and a long
//! keep-alive holds the card. The owner changes them on the screen or in the file.

use serde::{Deserialize, Serialize};

use crate::sections::SectionError;
use crate::settings::Settings;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct FootprintSection {
    /// Hours between two sweeps (1..=168).
    pub sweep_hours: u32,
    /// Days screenshots are kept (0..=3650, 0 = never trimmed by age).
    pub screenshot_days: u32,
    /// Days the images of a session are kept (0..=3650, 0 = never).
    pub image_days: u32,
    /// Days the output files of background tasks are kept (0..=3650, 0 = never).
    pub task_out_days: u32,
    /// Megabytes the logs may take (5..=2000).
    pub logs_max_mb: u32,
    /// Megabytes of cache a browser profile of the window may hold (10..=5000).
    pub cache_max_mb: u32,
    /// Megabytes the llama.cpp router's disk prompt cache may hold (256..=100000; local-models.md section 13.4).
    pub prompt_cache_max_mb: u32,
    /// Megabytes at which the audit log is sealed and a new file started (1..=1000).
    pub audit_rotate_mb: u32,
    /// Minutes a local model stays loaded after a conversation's request (0..=240).
    pub keep_alive_minutes: u32,
    /// Unload a local model KAgent loaded when nobody used it for its keep-alive.
    pub unload_idle: bool,
    /// Slow the background work on battery (footprint.md section 7.3).
    pub battery_saver: bool,
    /// Keep the window's browser alive while it is hidden (the behaviour before R4; footprint.md section 8). Off: it is closed.
    pub window_keep_warm: bool,
    /// Seconds a hidden window waits before its browser is closed (0..=3600; 0 = at once, the owner's decision of 2026-11-27).
    pub window_close_after_secs: u32,
    /// Start the window's browser with the memory flags of the plan (footprint.md section 8.4); off if one breaks the microphone or the orb.
    pub window_flags: bool,
    /// Which program shows the window: `browser` (default) or `tauri`, the host `kagent-window` when installed (shell.md section 10.11).
    pub window_host: crate::appwin::tauri_host::WindowHost,
}

impl Default for FootprintSection {
    fn default() -> Self {
        Self { sweep_hours: 24, screenshot_days: 7, image_days: 90, task_out_days: 14, logs_max_mb: 50, cache_max_mb: 200, prompt_cache_max_mb: 4096, audit_rotate_mb: 50, keep_alive_minutes: 10, unload_idle: true, battery_saver: true, window_keep_warm: false, window_close_after_secs: 0, window_flags: true, window_host: crate::appwin::tauri_host::WindowHost::Browser }
    }
}

impl FootprintSection {
    pub fn validate(&self) -> Result<(), SectionError> {
        let bad = |message: String| SectionError::Invalid { key: "footprint".into(), message };
        let range = |name: &str, v: u32, lo: u32, hi: u32| if (lo..=hi).contains(&v) { Ok(()) } else { Err(bad(format!("{name} must be between {lo} and {hi}, not {v}"))) };
        range("sweepHours", self.sweep_hours, 1, 168)?;
        range("screenshotDays", self.screenshot_days, 0, 3650)?;
        range("imageDays", self.image_days, 0, 3650)?;
        range("taskOutDays", self.task_out_days, 0, 3650)?;
        range("logsMaxMb", self.logs_max_mb, 5, 2000)?;
        range("cacheMaxMb", self.cache_max_mb, 10, 5000)?;
        range("promptCacheMaxMb", self.prompt_cache_max_mb, 256, 100_000)?;
        range("auditRotateMb", self.audit_rotate_mb, 1, 1000)?;
        range("keepAliveMinutes", self.keep_alive_minutes, 0, 240)?;
        range("windowCloseAfterSecs", self.window_close_after_secs, 0, 3600)
    }

    /// What the window's lifecycle reads.
    pub fn window_policy(&self) -> crate::appwin::lifecycle::Policy {
        crate::appwin::lifecycle::Policy { keep_warm: self.window_keep_warm, close_after: std::time::Duration::from_secs(u64::from(self.window_close_after_secs)), flags: self.window_flags, host: self.window_host }
    }

    /// The caps the sweep keeps to.
    pub fn caps(&self) -> kagent_core::footprint::growth::Caps {
        kagent_core::footprint::growth::Caps { screenshot_days: self.screenshot_days, image_days: self.image_days, task_out_days: self.task_out_days, logs_max_mb: self.logs_max_mb, cache_max_mb: self.cache_max_mb, prompt_cache_max_mb: self.prompt_cache_max_mb }
    }
}

impl Settings {
    /// The section as the daemon reads it (the defaults when it is missing or invalid).
    pub fn footprint_config(&self) -> FootprintSection {
        self.section::<FootprintSection>("footprint").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_defaults_are_the_plans_and_every_range_is_checked() {
        let c = FootprintSection::default();
        assert_eq!((c.sweep_hours, c.screenshot_days, c.image_days, c.keep_alive_minutes, c.unload_idle, c.battery_saver), (24, 7, 90, 10, true, true));
        assert!(c.validate().is_ok());
        for (key, v) in [("sweepHours", 0), ("sweepHours", 169), ("logsMaxMb", 4), ("cacheMaxMb", 9), ("promptCacheMaxMb", 255), ("promptCacheMaxMb", 100_001), ("auditRotateMb", 0), ("keepAliveMinutes", 241), ("screenshotDays", 4000), ("windowCloseAfterSecs", 3601)] {
            let mut j = serde_json::to_value(FootprintSection::default()).unwrap();
            j[key] = json!(v);
            let s: FootprintSection = serde_json::from_value(j).unwrap();
            assert!(s.validate().is_err(), "{key}={v}");
        }
        assert!(serde_json::from_value::<FootprintSection>(json!({"screenshotDay": 1})).is_err(), "a typo fails loudly");
        assert_eq!(c.window_host, crate::appwin::tauri_host::WindowHost::Browser, "the browser hosts the window until T4 (shell.md section 10.11)");
        let t: FootprintSection = serde_json::from_value(json!({"windowHost": "tauri"})).unwrap();
        assert_eq!(t.window_policy().host, crate::appwin::tauri_host::WindowHost::Tauri, "the setting reaches the window");
        assert!(serde_json::from_value::<FootprintSection>(json!({"windowHost": "electron"})).is_err());
    }

    #[test]
    fn the_caps_are_the_sweeps() {
        let c = FootprintSection { screenshot_days: 3, ..Default::default() }.caps();
        assert_eq!((c.screenshot_days, c.image_days, c.task_out_days, c.logs_max_mb, c.cache_max_mb, c.prompt_cache_max_mb), (3, 90, 14, 50, 200, 4096));
        assert_eq!(FootprintSection { prompt_cache_max_mb: 512, ..Default::default() }.caps().prompt_cache_max_mb, 512, "the router's prompt cache cap reaches the sweep");
    }
}
