//! The start at login (voice.md section 14.2): the conditions, the wait for an unlocked session, and the window
//! opened with the marker.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{login, Plan};
use crate::appwin::Mode;
use crate::AppState;

/// A locked session is waited for this long after the daemon's start.
pub const LOCK_WAIT: Duration = Duration::from_secs(10 * 60);
const LOCK_POLL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Start,
    Wait,
    GiveUp,
}

/// What to do now: `since_start` is the time since the daemon started. Unlocked after the ten minutes is too late.
pub fn lock_step(locked: bool, since_start: Duration) -> Step {
    if since_start > LOCK_WAIT {
        Step::GiveUp
    } else if locked {
        Step::Wait
    } else {
        Step::Start
    }
}

/// The plan for the session, from the settings as they are now; `None` when Listen on start is off.
fn plan_of(st: &AppState) -> Option<Plan> {
    let s = st.settings.read().unwrap();
    let voice = s.voice_config();
    voice.listen_on_start.then(|| Plan { greeting: s.startup.greeting.spoken, idle: Duration::from_secs(u64::from(voice.listen_on_start_idle_minutes) * 60) })
}

/// Daemon start. True when the window was opened with a marker (the usual start of the widget is then not needed).
pub async fn at_daemon_start(st: Arc<AppState>) -> bool {
    let begun = Instant::now();
    if plan_of(&st).is_none() {
        return false;
    }
    let identity = login::session_identity().await;
    let start = identity.as_ref().map(|(_, t)| *t);
    if !login::within_login_window(start, chrono::Local::now().naive_local(), login::LOGIN_WINDOW) {
        tracing::info!("listen on start: not started, the daemon did not start within 5 minutes of the login ({start:?})");
        return false;
    }
    loop {
        // The microphone's own read, which fails closed: an unknown or fake lock state is waited out, never an unlocked screen.
        match lock_step(crate::audio::lock::audio_locked().await != Some(false), begun.elapsed()) {
            Step::Start => break,
            Step::Wait => tokio::time::sleep(LOCK_POLL).await,
            Step::GiveUp => {
                tracing::info!("listen on start: not started, the session stayed locked for 10 minutes");
                return false;
            }
        }
    }
    // Read again: the owner may have switched it off while the screen was locked.
    let Some(plan) = plan_of(&st) else { return false };
    // Once per login: a restart of the daemon in the same login never opens the microphone (voice.md section 14.2).
    // The stamp lives in KAgent's own data folder (refused to the model's file and shell tools) and is keyed by the session's id and start.
    let data = crate::paths::Paths::resolve().data;
    let key = identity.as_ref().map(|(id, t)| format!("{id} {t}")).unwrap_or_default();
    if !login::once_per_login(&data, &key) {
        tracing::info!("listen on start: not started, this login already started it (or its stamp cannot be kept)");
        return false;
    }
    if st.windows.running().await {
        tracing::info!("listen on start: not started, KAgent's window is already open");
        return false;
    }
    // The daemon's own audio: the same plan and the same checks, then the session starts with no window (voice-audio.md section 4).
    let audio = st.settings.read().unwrap().voice_config().audio;
    if crate::audio::tray::login_plan(audio) == crate::audio::tray::LoginPlan::Daemon {
        let now = Instant::now();
        let marker = st.listen_start.issue(plan, now);
        st.listen_start.consume(&marker, now);
        tracing::info!("listen on start: starting the session in the daemon, no window");
        return match crate::audio::session::start(&st, crate::audio::session::OwnerStart::new(), None).await {
            Ok(_) => true,
            Err(e) => {
                st.listen_start.disarm();
                crate::audio::notice::refused(&st, &e.sentence()).await;
                false
            }
        };
    }
    let mode = if st.settings.read().unwrap().start_widget() { Mode::Compact } else { Mode::Full };
    let marker = st.listen_start.issue(plan, Instant::now());
    tracing::info!("listen on start: opening the window");
    crate::tray::set_window_with(&st, mode, Some(&format!("listen={marker}"))).await;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_session_is_waited_for_ten_minutes_after_the_daemons_start() {
        let s = Duration::from_secs;
        assert_eq!(lock_step(false, s(0)), Step::Start);
        assert_eq!(lock_step(false, s(600)), Step::Start, "unlocked at ten minutes");
        assert_eq!(lock_step(true, s(0)), Step::Wait);
        assert_eq!(lock_step(true, s(600)), Step::Wait);
        assert_eq!(lock_step(true, s(601)), Step::GiveUp);
        assert_eq!(lock_step(false, s(601)), Step::GiveUp, "unlocked too late: not at all");
    }
}
