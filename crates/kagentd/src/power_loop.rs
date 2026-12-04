//! The poller of the power state (docs/specs/footprint.md section 7.3): reads `platform::power` every minute (every three while the
//! daemon is idle) and hands it to `kagent_core::power`, which every consumer asks. File reads only; no process.

use std::sync::Arc;
use std::time::Duration;

use kagent_core::platform::power::{self, Reading};

use crate::AppState;

/// The reading: the machine's, or the test seam `KAGENT_FAKE_POWER` (`battery` or `mains`; a debug build only, `seams.rs`).
pub fn read() -> Reading {
    match crate::seams::seam("KAGENT_FAKE_POWER").as_deref() {
        Some("battery") => Reading { on_battery: true, battery_present: true, percent: Some(50) },
        Some("mains") => Reading { on_battery: false, battery_present: true, percent: Some(100) },
        _ => power::system(),
    }
}

pub fn poll_once(saver: bool) {
    kagent_core::power::set_enabled(saver);
    kagent_core::power::set(read(), chrono::Utc::now().timestamp());
}

pub fn start(st: &Arc<AppState>) {
    let st = st.clone();
    poll_once(st.growth.config().battery_saver);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(kagent_core::idle::stretch(Duration::from_secs(60)).min(Duration::from_secs(180))).await;
            poll_once(st.growth.config().battery_saver);
        }
    });
}

/// After a settings change: the switch is read at once.
pub fn after_settings(st: &Arc<AppState>) {
    kagent_core::power::set_enabled(st.growth.config().battery_saver);
}
