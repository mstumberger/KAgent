//! The tray, listen on start and the daemon's audio (voice-audio.md section 4): what a click or the start after login does when
//! `voice.audio` says the daemon records, as pure functions (the actions themselves are `tray.rs` and `listen_start/start.rs`).

use std::sync::Arc;

use serde_json::Value;

use super::session::{self, OwnerStart};
use crate::sections::VoiceAudio;
use crate::AppState;

/// What the tray's Listen does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenPlan {
    /// The daemon records and plays: no window, no page.
    Daemon,
    /// The open window's page records (the `voice_start` command of the tray).
    Page,
    /// No window: open the widget with the one-time marker, and its page listens.
    Window,
}

pub fn listen_plan(audio: VoiceAudio, window_running: bool) -> ListenPlan {
    match (audio, window_running) {
        (VoiceAudio::Daemon, _) => ListenPlan::Daemon,
        (VoiceAudio::Page, true) => ListenPlan::Page,
        (VoiceAudio::Page, false) => ListenPlan::Window,
    }
}

/// The tray's Listen: with the daemon's audio the owner's click starts the session here (no window, no page) or says why it did not; the
/// plan is returned for the tray to do the rest (the page's command, or the window with the marker).
pub async fn listen(st: &Arc<AppState>) -> ListenPlan {
    let audio = st.settings.read().unwrap().voice_config().audio;
    let plan = listen_plan(audio, st.windows.running().await);
    if plan == ListenPlan::Daemon {
        if let Err(e) = session::start(st, OwnerStart::new(), None).await {
            super::notice::refused(st, &e.sentence()).await;
        }
    }
    plan
}

/// The tray's Stop listening and Stop all: the daemon's microphone closes (stopping is always allowed).
pub fn stop(st: &AppState) {
    st.voice_audio.stop();
}

/// The tray's mute: true when it was the daemon's session that was muted or unmuted.
pub fn toggle_mute(st: &AppState) -> bool {
    st.voice_audio.running() && st.voice_audio.mute(!st.voice_audio.muted())
}

/// What listen on start does after login: with the daemon's audio, no window is opened (the session starts at once); else the window
/// is opened with the marker as before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginPlan {
    Daemon,
    Window,
}

pub fn login_plan(audio: VoiceAudio) -> LoginPlan {
    match audio {
        VoiceAudio::Daemon => LoginPlan::Daemon,
        VoiceAudio::Page => LoginPlan::Window,
    }
}

/// The voice state the tray draws: the page's report, with the daemon's own session over it when one runs (the daemon knows; the page may
/// not be open). Returns the status, whether it is muted and whether the session is the daemon's.
pub fn merged(page_status: &str, page_muted: bool, daemon: &Value) -> (String, bool, bool) {
    if daemon.get("running").and_then(Value::as_bool) == Some(true) {
        (String::from("live"), daemon.get("muted").and_then(Value::as_bool).unwrap_or(false), true)
    } else {
        (page_status.to_string(), page_muted, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn listen_goes_where_the_audio_is() {
        assert_eq!(listen_plan(VoiceAudio::Daemon, false), ListenPlan::Daemon, "no window is opened");
        assert_eq!(listen_plan(VoiceAudio::Daemon, true), ListenPlan::Daemon, "an open window is not asked for the microphone either");
        assert_eq!(listen_plan(VoiceAudio::Page, true), ListenPlan::Page);
        assert_eq!(listen_plan(VoiceAudio::Page, false), ListenPlan::Window);
    }

    #[test]
    fn listen_on_start_opens_no_window_for_the_daemons_audio() {
        assert_eq!(login_plan(VoiceAudio::Daemon), LoginPlan::Daemon);
        assert_eq!(login_plan(VoiceAudio::Page), LoginPlan::Window);
    }

    #[test]
    fn the_daemons_session_is_drawn_over_the_pages_report() {
        let on = json!({"running": true, "muted": true});
        assert_eq!(merged("idle", false, &on), ("live".into(), true, true), "no page is open and the tray still listens");
        let off = json!({"running": false});
        assert_eq!(merged("live", true, &off), ("live".into(), true, false), "the page's own session is as it reports");
        assert_eq!(merged("idle", false, &Value::Null), ("idle".into(), false, false));
    }
}
