//! The parts of `AppWindows` that close the window's browser when it has been hidden (footprint.md section 8, `lifecycle.rs`).

use std::sync::Arc;
use std::time::Duration;

use kagent_core::platform::{desktop, Desktop};
use kagent_core::tools::exec::exec;
use tokio::time::Instant;

use super::lifecycle::{self, Fut, Host, Policy};
use super::{browser_procs, ctx, layout, AppWindows, Mode};

/// How long the browser has to end after the window manager asked it to close; after that it is told to end, then killed.
const GRACE: Duration = Duration::from_secs(5);
/// The longest a show waits for a close: the grace, the end request and the kill, with a margin.
const CLOSE_WAIT: Duration = Duration::from_secs(20);

impl AppWindows {
    pub fn policy(&self) -> Policy {
        *self.policy.lock().unwrap()
    }

    /// The settings changed: a switch turned off or a shorter delay counts from the hide that already happened.
    pub fn set_policy(&self, policy: Policy) {
        // A new choice of host is a new try: the way back of shell.md section 10.14 ends.
        if std::mem::replace(&mut *self.policy.lock().unwrap(), policy).host != policy.host {
            self.health.lock().unwrap().reset();
        }
        self.bump();
    }

    /// Since when the window is hidden (`None` while it is shown or closed).
    pub fn hidden_since(&self) -> Option<Instant> {
        *self.hidden_since.lock().unwrap()
    }

    /// The mode went from `previous` to `mode`: hiding starts the count, showing ends it.
    pub(crate) fn note_hidden(&self, previous: Mode, mode: Mode) {
        {
            let mut since = self.hidden_since.lock().unwrap();
            *since = match (mode, previous) {
                (Mode::Hidden, Mode::Hidden) => since.or(Some(Instant::now())),
                (Mode::Hidden, _) => Some(Instant::now()),
                _ => None,
            };
        }
        if mode == Mode::Hidden && previous != Mode::Hidden {
            self.went_out_of_sight();
        }
    }

    /// `f` is called each time the window goes from shown to hidden, or ends while it was shown. A hidden page is not unloaded, so it says
    /// nothing itself: what may stand only while the owner looks at it ends here (remote.md section 7.6).
    pub fn when_out_of_sight(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.out_of_sight.set(Box::new(f));
    }

    pub(super) fn went_out_of_sight(&self) {
        if let Some(f) = self.out_of_sight.get() {
            f();
        }
    }

    /// Close the window's browser: the window manager is asked first (the page saves what it keeps while it ends), the process is
    /// told to end after `GRACE` and killed after that. The mode stays hidden; a reopen starts a browser again in the place
    /// `window.json` stored when the window was hidden.
    pub async fn close_browser(&self) {
        self.closing.send_replace(true);
        self.close_browser_inner("it was hidden").await;
        self.closing.send_replace(false);
    }

    /// The owner quit KAgent (the tray's Quit): the window ends with the daemon, shown or hidden, in the same steps. A window left
    /// on the screen has no border and no daemon behind its page: nothing the owner can close it with (footprint.md section 8.1).
    pub async fn close_for_quit(&self) {
        self.closing.send_replace(true);
        self.close_browser_inner("the owner quit KAgent").await;
        self.closing.send_replace(false);
    }

    /// The browser of this daemon's window and its launcher, by the profile (`browser_procs.rs`): also one this daemon did not
    /// start (a window adopted after a restart), and the browser a launcher script started as its own child.
    fn browser_pids(&self) -> Vec<u32> {
        browser_procs::running(&super::profile::path(&self.data))
    }

    /// Wait for a running `close_browser` to end (at most `CLOSE_WAIT`), so a show starts a new browser instead of using the dying one.
    pub(super) async fn wait_closed(&self) {
        let mut rx = self.closing.subscribe();
        let _ = tokio::time::timeout(CLOSE_WAIT, async {
            while *rx.borrow_and_update() {
                if rx.changed().await.is_err() {
                    break;
                }
            }
        })
        .await;
    }

    async fn close_browser_inner(&self, why: &str) {
        // The Tauri host ends when told to (and when its input ends); the window manager is not asked (shell.md section 10.11).
        let tauri = self.quit_host().await;
        let c = ctx();
        let id = match self.known_id() {
            Some(id) => Some(id),
            None if tauri => None,
            None => self.window_id().await,
        };
        if tauri {
            let mut waited = Duration::ZERO;
            while !self.child_ended() && waited < GRACE {
                tokio::time::sleep(Duration::from_millis(100)).await;
                waited += Duration::from_millis(100);
            }
        } else if cfg!(test) {
            // A test never closes a window of the desktop it runs on.
        } else if desktop() == Desktop::Kde {
            let _ = kagent_core::tools::apps::run_kwin_script(&c, &layout::kwin_close_script()).await;
        } else if let Some(id) = &id {
            let _ = exec(&c, &["wmctrl", "-i", "-c", id]).run().await;
        }
        let ended = |this: &Self| this.child_ended() && this.browser_pids().is_empty();
        let mut waited = Duration::ZERO;
        while !ended(self) && waited < GRACE && self.window_id().await.is_some() {
            tokio::time::sleep(Duration::from_millis(250)).await;
            waited += Duration::from_millis(250);
        }
        if !ended(self) {
            // The child may be a launcher script: the signal goes to the browser itself too.
            signal("-TERM", self.pid().into_iter().chain(self.browser_pids())).await;
            for _ in 0..12 {
                if ended(self) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
        self.close();
        signal("-KILL", self.browser_pids()).await;
        *self.hidden_since.lock().unwrap() = None;
        tracing::info!("window: closed ({why})");
    }

    /// Whether the browser this daemon started has ended (or none was started by it).
    pub(super) fn child_ended(&self) -> bool {
        let mut ch = self.child.lock().unwrap();
        match ch.as_mut() {
            Some(c) => !matches!(c.try_wait(), Ok(None)),
            None => true,
        }
    }
}

/// Send `how` (`-TERM`, `-KILL`) to `pids`; nothing is started for none.
async fn signal(how: &str, pids: impl IntoIterator<Item = u32>) {
    let mut pids: Vec<String> = pids.into_iter().map(|p| p.to_string()).collect();
    pids.sort();
    pids.dedup();
    if !pids.is_empty() {
        let _ = kagent_core::footprint::tokio_command("kill").arg(how).args(&pids).status().await;
    }
}

/// The window and the page's voice state as the loop reads them.
pub struct Live {
    pub windows: Arc<AppWindows>,
    pub ui: Arc<crate::ui::UiHub>,
    /// How many approval cards wait for the owner (the broker's).
    pub cards: Arc<dyn Fn() -> usize + Send + Sync>,
    /// Whether a voice connection of a page is open in the daemon now (`AppState::live_sessions`).
    pub voice_open: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Host for Live {
    fn hidden_since(&self) -> Option<Instant> {
        self.windows.hidden_since()
    }
    fn voice_active(&self) -> bool {
        page_needed((self.voice_open)(), &self.ui.voice(), self.windows.tauri_running(), (self.cards)())
    }
    fn policy(&self) -> Policy {
        self.windows.policy()
    }
    fn running(&self) -> Fut<bool> {
        let w = self.windows.clone();
        Box::pin(async move { w.running().await })
    }
    fn close_browser(&self) -> Fut<()> {
        let w = self.windows.clone();
        Box::pin(async move { w.close_browser().await })
    }
    fn changed(&self) -> Arc<tokio::sync::Notify> {
        self.windows.lifecycle_changed.clone()
    }
}

/// A voice session lives in the page: its status is not `idle` or `error` (the page reports it every few seconds). A page that only shows
/// a session of the daemon's own audio (`voice.audio = daemon`, voice-audio.md section 8) reports `daemon`: that session does not hold the window.
pub fn voice_is_active(voice: &serde_json::Value) -> bool {
    voice.get("status").and_then(serde_json::Value::as_str).is_some_and(|s| !matches!(s, "idle" | "error" | "daemon"))
}

/// Whether a hidden window must be left alone because the page is needed (pure, tested): a voice session lives in it (its microphone
/// and its playback are the page's), or, with the Tauri host, an approval card waits and its page is where the owner answers it
/// (shell.md section 10.13). The browser's window is closed with a card waiting, as before (`card_notice.rs`).
/// `voice_open` is the daemon's own knowledge: the page reports its voice state only every few seconds, so a window hidden right after a
/// session started would be closed with the owner talking in it.
pub fn page_needed(voice_open: bool, voice: &serde_json::Value, tauri_host: bool, cards_waiting: usize) -> bool {
    voice_open || voice_is_active(voice) || (tauri_host && cards_waiting > 0)
}

/// Start the loop: the window is closed when it has been hidden.
pub fn start(windows: Arc<AppWindows>, ui: Arc<crate::ui::UiHub>, cards: Arc<dyn Fn() -> usize + Send + Sync>, voice_open: Arc<dyn Fn() -> bool + Send + Sync>) {
    tokio::spawn(async move { lifecycle::run(&Live { windows, ui, cards, voice_open }).await });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The browsers on PATH are launcher scripts (`/usr/bin/brave-browser`, `google-chrome`): the browser is the script's child and
    /// the script waits for it. Found 2026-12-31: Quit ended the script only, and the widget stayed on the desktop with no daemon.
    #[tokio::test]
    async fn closing_ends_the_browser_behind_its_launcher_script() {
        let d = tempfile::tempdir().unwrap();
        let profile = super::super::profile::path(d.path());
        let browser = d.path().join("browser");
        // It ends when it is told to; its short sleeps end by themselves.
        kagent_core::testkit::write_program(&browser, "#!/bin/bash\ntrap 'exit 0' TERM\nwhile :; do sleep 0.1; done\n");
        let launcher = d.path().join("launcher");
        kagent_core::testkit::write_program(&launcher, "#!/bin/bash\n\"$@\"\nexit 0\n");
        let w = AppWindows::new(d.path(), 7878);
        let child = kagent_core::footprint::tokio_command(&launcher).arg(&browser).arg(format!("--user-data-dir={}", profile.display())).spawn().unwrap();
        *w.child.lock().unwrap() = Some(child);
        for _ in 0..100 {
            if browser_procs::running(&profile).len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(browser_procs::running(&profile).len(), 2, "the launcher and the browser run");
        w.close_for_quit().await;
        let left = browser_procs::running(&profile);
        for pid in &left {
            let _ = std::process::Command::new("kill").args(["-KILL", &pid.to_string()]).status();
        }
        assert!(left.is_empty(), "the browser itself is ended, not only its launcher: {left:?}");
        assert!(w.child_ended());
    }

    #[test]
    fn the_page_is_needed_for_a_voice_session_and_for_a_waiting_card_of_the_tauri_host_only() {
        let idle = json!({"status": "idle"});
        let live = json!({"status": "live"});
        assert!(!page_needed(false, &idle, true, 0));
        assert!(page_needed(true, &idle, true, 0), "the connection is open and the page has not reported it yet");
        assert!(page_needed(true, &serde_json::Value::Null, false, 0), "the same for the browser's window");
        assert!(!page_needed(false, &serde_json::Value::Null, true, 0), "no report: no session");
        assert!(!page_needed(false, &json!({"status": "error"}), true, 0));
        for status in ["live", "connecting", "listening"] {
            assert!(page_needed(false, &json!({"status": status}), false, 0), "{status}");
        }
        assert!(!page_needed(false, &json!({"status": "daemon"}), true, 0), "a page that only shows the daemon's session does not keep the window");
        assert!(!page_needed(false, &json!({"status": "daemon"}), false, 0));
        assert!(page_needed(false, &live, true, 3));
        assert!(page_needed(false, &idle, true, 1), "a card waits: the owner answers it in the page");
        assert!(!page_needed(false, &idle, false, 1), "the browser's window is closed as before: the card is the daemon's");
    }
}
