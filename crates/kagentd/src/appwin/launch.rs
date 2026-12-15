//! Starting the window's browser (shell.md sections 10.8, 10.9): on KDE a script that waits for the window is loaded first, so the
//! window is put into its mode the moment it appears; it stays loaded and keeps the window's border off.

use kagent_core::platform::{desktop, Desktop};

use super::watch::{self, Live};
use super::*;

/// Where a freshly started window goes: the stored place when it is sane, else the default spot (pure, tested).
pub(super) fn launch_place(mode: Mode, compact: Option<Geom>, full: Option<Geom>) -> Place {
    match mode {
        Mode::Compact => compact.filter(sane_compact).map(Place::At).unwrap_or(Place::Default),
        Mode::Full => full.filter(sane_full).map(Place::At).unwrap_or(Place::Default),
        Mode::Hidden => Place::Keep,
    }
}

impl AppWindows {
    /// Start the window. `query` e.g. `compact&listen=<marker>`; `mode` and the stored place are what the watching script applies.
    pub(super) async fn launch(&self, mode: Mode, query: &str, hash: &str) -> Result<(), String> {
        // `footprint.windowHost` (shell.md section 10.11): the Tauri host when asked for and installed, else the browser.
        match self.chosen_host() {
            super::tauri_host::Chosen::Tauri(bin) => {
                let run = which("systemd-run");
                match self.launch_tauri(&bin, mode, query, hash, scope::under_systemd(), run.as_deref()).await {
                    Ok(()) => return Ok(()),
                    // A host that cannot even be started is an end too: the second one opens the browser (shell.md section 10.14).
                    Err(e) => {
                        if self.health.lock().unwrap().ended(std::time::Instant::now(), false) != super::fallback::Verdict::FallBack {
                            return Err(e);
                        }
                        self.announce_fallback();
                    }
                }
            }
            super::tauri_host::Chosen::BrowserInstead => tracing::warn!("window: footprint.windowHost is tauri but kagent-window is not installed; the browser opens the window"),
            super::tauri_host::Chosen::Browser => {}
        }
        if self.test_browser_launch() {
            return Err("a test starts no browser".into());
        }
        let Some(bin) = Self::browser() else {
            return Err("no Chromium-family browser (Brave, Chrome, Chromium, Edge) to host KAgent's window".into());
        };
        let profile = profile::path(&self.data);
        let _ = std::fs::create_dir_all(&profile);
        profile::migrate(&self.data);
        if let Err(e) = grant_mic(&profile, &format!("http://127.0.0.1:{}", self.port)) {
            tracing::warn!("could not pre-allow the microphone: {e}");
        }
        if let Err(e) = prefer_system_frame(&profile) {
            tracing::warn!("could not ask for the system frame: {e}");
        }
        let a = self.command_line(&bin, query, hash, scope::under_systemd(), which("systemd-run").as_deref());
        let spawn = async {
            let child = kagent_core::footprint::tokio_command(&a[0])
                .args(&a[1..])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("{bin}: {e}"))?;
            *self.child.lock().unwrap() = Some(child);
            Ok(())
        };
        // On KDE the window is mapped invisible and shown when its page says it is ready (`show.rs`).
        let hold = self.hold_for_launch();
        let started = if desktop() == Desktop::Kde {
            let saved = self.saved();
            let script = watch::kwin_watch_script(mode, launch_place(mode, saved.compact, saved.full), hold);
            // The script stays loaded for the life of the window: it keeps the border off (shell.md section 10.9).
            let (started, kept) = watch::watched_spawn(std::sync::Arc::new(Live), script, spawn).await;
            self.keep_script(kept);
            started
        } else {
            spawn.await
        };
        if let Err(e) = started {
            self.open_gate();
            return Err(e);
        }
        // Wait for the window to map (up to ~6 s).
        let mut seen = false;
        for _ in 0..24 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if self.window_id().await.is_some() {
                seen = true;
                break;
            }
        }
        if !seen {
            tracing::warn!("window: the browser started but no window appeared in 6 s");
        }
        if hold {
            self.window_seen();
        }
        self.bump();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_window_goes_where_it_was_stored_when_that_is_sane() {
        let widget = Geom { x: 10, y: 20, w: 340, h: 460 };
        let main = Geom { x: 100, y: 50, w: 1200, h: 824 };
        assert_eq!(launch_place(Mode::Compact, Some(widget), Some(main)), Place::At(widget));
        assert_eq!(launch_place(Mode::Full, Some(widget), Some(main)), Place::At(main));
        assert_eq!(launch_place(Mode::Compact, None, None), Place::Default);
        assert_eq!(launch_place(Mode::Compact, Some(Geom { x: 10, y: 0, w: 390, h: 124 }), None), Place::Default, "a bad drag is not used");
        assert_eq!(launch_place(Mode::Full, Some(widget), None), Place::Default);
    }
}
