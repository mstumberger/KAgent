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
    ["notify-send", "-a", "KAgent", "--urgency", "normal", "-A", "stop=Stop", "--wait", "--", "KAgent is listening", "The microphone is on and no window is shown. Press Stop, or use the tray, to end it."].map(String::from).to_vec()
}

/// What `notify-send --wait` printed: the Stop action was pressed.
pub fn wants_stop(stdout: &str) -> bool {
    stdout.trim() == STOP
}

/// Only with the desktop channel on and no window shown: the notification is the one visible sign when the tray is hidden.
pub fn should_show(desktop_on: bool, window_running: bool) -> bool {
    desktop_on && !window_running
}

/// Show the notification while the session runs; Stop ends the session. Its process is killed when the session is over.
pub async fn listening(st: Arc<AppState>) {
    let argv = listening_argv();
    // Only the system's `notify-send` (platform::trusted); a failure is no notification, and the session goes on (the tray shows it).
    let kagent_core::platform::trusted::Found::Trusted(program) = kagent_core::platform::trusted::find(&argv[0]) else { return };
    let mut c = kagent_core::footprint::tokio_command(program);
    c.args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    let Ok(mut child) = c.spawn() else { return };
    let Some(mut out) = child.stdout.take() else { return };
    let mut said = String::new();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            r = out.read_to_string(&mut said) => {
                if r.is_ok() && wants_stop(&said) {
                    st.voice_audio.stop();
                }
                break;
            }
            _ = tick.tick() => {
                if !st.voice_audio.running() {
                    break;
                }
            }
        }
    }
    let _ = child.kill().await;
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

    #[test]
    fn only_the_stop_action_stops_it() {
        assert!(wants_stop("stop\n"));
        assert!(!wants_stop(""));
        assert!(!wants_stop("default\n"), "a click on the bubble is not Stop");
        assert!(!wants_stop("stop now"));
    }

    #[test]
    fn it_is_shown_only_with_no_window_and_the_desktop_channel_on() {
        assert!(should_show(true, false));
        assert!(!should_show(true, true), "the window shows it");
        assert!(!should_show(false, false), "a test daemon sends nothing to the desktop");
    }
}
