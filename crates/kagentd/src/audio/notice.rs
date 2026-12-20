//! What the owner is told about the daemon's microphone (voice-audio.md section 4, rule 4): one desktop notification "KAgent is listening"
//! with the action Stop when a session starts with no window shown, and the sentence of a refusal when the owner's click or the start
//! after login could not open it.

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::notify::{Channel, Notification, Urgency};
use crate::AppState;

/// The action's name: what `notify-send -A` prints when it is pressed.
const STOP: &str = "stop";

/// The notification with its Stop action (`notify-send -A`, `--wait`: it prints the action's name when one is pressed).
pub fn listening_argv() -> Vec<String> {
    ["notify-send", "-a", "KAgent", "--urgency", "normal", "-A", "stop=Stop", "--expire-time", "10000", "--wait", "--", "KAgent is listening", "The microphone is on and no window is shown. Press Stop, or use the tray, to end it."].map(String::from).to_vec()
}

/// A notification that ended without the owner pressing Stop (it expired on its own, or he closed it) is shown again, but not sooner than
/// this: the next attempt, never a flood.
pub const RESHOW_AFTER: Duration = Duration::from_secs(30);

/// Whether a notification that ended at `ended` may be shown again at `now` (pure).
pub fn reshow_due(ended: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    ended.is_none_or(|t| now.duration_since(t) >= RESHOW_AFTER)
}

/// What `notify-send --wait` printed: the Stop action was pressed.
pub fn wants_stop(stdout: &str) -> bool {
    stdout.trim() == STOP
}

/// Whether the notification is shown now (pure): the desktop channel is on and no KAgent window is VISIBLE. A window that is hidden or
/// closed is not a sign for the owner, and one that is open is.
pub fn should_show(desktop_on: bool, window_visible: bool) -> bool {
    desktop_on && !window_visible
}

/// The sentence of the session view when no notification could be shown (the tray still shows the session).
pub const NONE_SHOWN: &str = "no notification could be shown";

async fn window_visible(st: &AppState) -> bool {
    st.windows.running().await && *st.windows.mode.lock().unwrap() != crate::appwin::Mode::Hidden
}

fn say(st: &AppState, session: &str, text: &str) {
    let _ = st.events.send(kagent_core::protocol::AgentEvent::VoiceFrame { session_id: session.into(), frame: serde_json::json!({"type": "notice", "text": text}) });
}

/// The notification process, started: `Err` when there is no trusted `notify-send` or it did not start.
fn show() -> Result<tokio::process::Child, String> {
    let argv = listening_argv();
    // Only the system's `notify-send` (platform::trusted).
    let program = match kagent_core::platform::trusted::find(&argv[0]) {
        kagent_core::platform::trusted::Found::Trusted(p) => p,
        kagent_core::platform::trusted::Found::Untrusted(why) => return Err(why),
        kagent_core::platform::trusted::Found::Missing => return Err("notify-send is not installed".into()),
    };
    let mut c = kagent_core::footprint::tokio_command(program);
    c.args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    c.spawn().map_err(|e| format!("notify-send did not start: {e}"))
}

/// While the session runs: the notification is on whenever no window is visible (at the start, and also when the window is hidden or
/// closed during the session), and off when one is. Stop ends the session. If it cannot be shown (desktop notifications off, no trusted
/// `notify-send`, it fails) the session goes on, a warning is logged and the session view says so.
pub async fn listening(st: Arc<AppState>, session: String) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut shown: Option<tokio::process::Child> = None;
    let mut ended: Option<std::time::Instant> = None;
    let (mut told, mut was_on) = (false, st.notifier.desktop_on());
    loop {
        tick.tick().await;
        if !st.voice_audio.running() {
            break;
        }
        let on = st.notifier.desktop_on();
        if on != was_on {
            // Notifications switched on or off during the session: used from now on, and the sentence is said again when they go off.
            was_on = on;
            told = false;
        }
        let visible = window_visible(&st).await;
        if !should_show(on, visible) {
            if !on && !told {
                told = true;
                tracing::warn!("voice audio: desktop notifications are off, no notification of the open microphone");
                say(&st, &session, NONE_SHOWN);
            }
            if visible {
                if let Some(mut c) = shown.take() {
                    let _ = c.kill().await;
                }
                ended = None;
            }
            continue;
        }
        if shown.is_none() && !told && reshow_due(ended, std::time::Instant::now()) {
            match show() {
                Ok(c) => shown = Some(c),
                Err(why) => {
                    told = true;
                    tracing::warn!("voice audio: no notification of the open microphone: {why}");
                    say(&st, &session, NONE_SHOWN);
                }
            }
        }
        // Answered or gone: Stop ends the session; anything else (it expired, he closed it) is shown again at the next attempt.
        if let Some(c) = shown.as_mut() {
            if matches!(c.try_wait(), Ok(Some(_))) {
                let mut said = String::new();
                if let Some(mut out) = c.stdout.take() {
                    let _ = tokio::time::timeout(Duration::from_millis(500), out.read_to_string(&mut said)).await;
                }
                if wants_stop(&said) {
                    st.voice_audio.stop();
                }
                shown = None;
                ended = Some(std::time::Instant::now());
            }
        }
    }
    if let Some(mut c) = shown {
        let _ = c.kill().await;
    }
}

/// Tell the owner a start did not happen, in words that say where to set it: a toast for an open window, a desktop notification for none.
pub async fn refused(st: &AppState, sentence: &str) {
    tracing::warn!("voice audio: not started: {sentence}");
    let _ = st.events.send(kagent_core::protocol::AgentEvent::notice("warn", sentence));
    let _ = st.notifier.send(Notification { title: "KAgent: the microphone stays off".into(), body: sentence.into(), urgency: Urgency::Normal, channels: vec![Channel::Desktop] }).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notification_has_a_stop_action_and_says_what_it_is() {
        let a = listening_argv();
        assert_eq!(a[0], "notify-send");
        assert!(a.windows(2).any(|w| w == ["-A", "stop=Stop"]) && a.contains(&"--wait".to_string()));
        let sep = a.iter().position(|x| x == "--").unwrap();
        assert_eq!(a[sep + 1], "KAgent is listening", "the text follows `--`: never an option");
    }

    /// S5 of the second review: the notification expires by itself soon, and one that ended without Stop comes back, not at once.
    #[test]
    fn the_notification_stays_until_the_owner_acts_and_comes_back_after_it_went() {
        let a = listening_argv();
        assert!(a.windows(2).any(|w| w == ["--expire-time", "10000"]), "a finite expiry: no notice is left standing: {a:?}");
        assert!(!a.windows(2).any(|w| w == ["--expire-time", "0"]) && !a.iter().any(|x| x.starts_with("--replace-id") || x == "--print-id"), "{a:?}");
        let now = std::time::Instant::now();
        assert!(reshow_due(None, now), "never shown: shown");
        assert!(!reshow_due(Some(now), now), "it just went: not a flood");
        assert!(reshow_due(Some(now), now + RESHOW_AFTER), "an expired or closed one is shown again at the next attempt");
    }

    #[test]
    fn only_the_stop_action_stops_it() {
        assert!(wants_stop("stop\n"));
        assert!(!wants_stop(""));
        assert!(!wants_stop("default\n"), "a click on the bubble is not Stop");
        assert!(!wants_stop("stop now"));
    }

    #[test]
    fn it_is_shown_whenever_no_window_is_visible_and_the_desktop_channel_is_on() {
        assert!(should_show(true, false), "no window, or a hidden one, or a closed one");
        assert!(!should_show(true, true), "a visible window is the sign");
        assert!(!should_show(false, false), "a test daemon sends nothing to the desktop: the view says so");
    }

    #[test]
    fn the_sentence_of_the_view_is_plain() {
        assert_eq!(NONE_SHOWN, "no notification could be shown");
    }
}
