//! The mode changes of the window: set, geometry, adopt, show, toggle, close; moved from appwin.rs.

use super::*;

impl AppWindows {
    /// Put the window into a mode, starting it when needed. The caller also tells the
    /// page to switch its layout (`uiCommand layout`).
    pub async fn set_mode(&self, mode: Mode) -> Result<(), String> {
        self.set_mode_with(mode, None).await
    }

    /// `set_mode`, with `extra` added to the address of a window that is started (`listen=<marker>`, voice.md section 14).
    pub async fn set_mode_with(&self, mode: Mode, extra: Option<&str>) -> Result<(), String> {
        // A show during the 5 to 8 seconds of a close would be applied to the dying window (shell.md section 10.8).
        self.wait_closed().await;
        if !self.running().await {
            if mode == Mode::Hidden {
                return Ok(());
            }
            // `resume`: the page opens at the place the last window was closed at (footprint.md section 8.2).
            let q = if mode == Mode::Compact { "compact&resume" } else { "resume" };
            let q = match extra {
                Some(extra) => format!("{q}&{extra}"),
                None => q.to_string(),
            };
            self.launch(mode, &q, "").await?;
        }
        let previous = *self.mode.lock().unwrap();
        // Leaving a visible mode: remember where the widget or the main window was (the main window with its frame).
        if previous != mode && previous != Mode::Hidden {
            if let Some(g) = self.geometry().await {
                match previous {
                    Mode::Compact if sane_compact(&g) => self.save(|s| s.compact = Some(g)),
                    // A maximized main window is not stored: it comes back at its size from before the maximize.
                    Mode::Full if !self.is_maximized() => {
                        let framed = crate::rounded::frame_extents(&self.window_id_cached().await.unwrap_or_default()).map(|e| frame_geom(g, e)).unwrap_or(g);
                        if sane_full(&framed) {
                            self.save(|s| s.full = Some(framed));
                        }
                    }
                    _ => {}
                }
            }
        }
        let saved = self.saved();
        let place = match mode {
            Mode::Compact if previous != Mode::Compact => saved.compact.filter(sane_compact).map(Place::At).unwrap_or(Place::Default),
            Mode::Full if previous != Mode::Full => saved.full.filter(sane_full).map(Place::At).unwrap_or(Place::Default),
            _ => Place::Keep,
        };
        // A switch of a running window stays visible (shell.md section 10.9): making it invisible for a switch was the blink.
        // Only a launch is held until the page's first paint (`launch.rs`).
        if mode == Mode::Hidden {
            self.open_gate();
        }
        self.apply(mode, place).await;
        *self.mode.lock().unwrap() = mode;
        self.note_hidden(previous, mode);
        if mode != Mode::Hidden {
            *self.last_visible.lock().unwrap() = mode;
            self.save(|s| s.mode = Some(mode));
        }
        self.bump();
        Ok(())
    }

    /// The window's client geometry (`xwininfo`; read when the mode changes, not per step).
    async fn geometry(&self) -> Option<Geom> {
        let id = self.window_id().await?;
        exec(&ctx(), &["xwininfo", "-id", &id]).run().await.ok().and_then(|r| parse_xwininfo(&r.stdout))
    }

    /// Daemon restart with the window still open: take its mode from `window.json` (from its size
    /// when none is stored) instead of changing it, and give it that mode's frame (a window of an
    /// older daemon was frameless in full mode too). Returns false when there is no window to adopt.
    pub async fn adopt_existing(&self) -> bool {
        let Some(id) = self.window_id().await else { return false };
        let c = ctx();
        let g = self.geometry().await;
        let hidden = exec(&c, &["xprop", "-id", &id, "_NET_WM_STATE"]).run().await.is_ok_and(|r| r.stdout.contains("_NET_WM_STATE_HIDDEN"));
        let visible = adopted_mode(self.saved().mode, g);
        *self.last_visible.lock().unwrap() = visible;
        let mode = if hidden { Mode::Hidden } else { visible };
        *self.mode.lock().unwrap() = mode;
        self.note_hidden(Mode::Compact, mode);
        if mode != Mode::Hidden {
            self.show_now().await;
            self.apply(mode, Place::Keep).await;
        }
        self.keep_adopted(visible).await;
        self.bump();
        true
    }

    /// Show again in the last visible mode (tray left click on a hidden window).
    pub async fn show(&self) -> Result<Mode, String> {
        let m = *self.last_visible.lock().unwrap();
        self.set_mode(m).await.map(|_| m)
    }

    /// Tray left click: hide when visible, show when hidden or not running.
    pub async fn toggle(&self) -> Result<Mode, String> {
        let visible = *self.mode.lock().unwrap() != Mode::Hidden && self.running().await;
        if visible {
            self.set_mode(Mode::Hidden).await.map(|_| Mode::Hidden)
        } else {
            self.show().await
        }
    }

    pub fn close(&self) {
        // The Tauri host's input ends with it: a host whose input ends ends too. The daemon asked: not a failed start.
        self.quit_gen.store(self.host_gen.load(std::sync::atomic::Ordering::SeqCst), std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut host) = self.host_in.try_lock() {
            *host = None;
        }
        if let Some(mut c) = self.child.lock().unwrap().take() {
            let _ = c.start_kill();
        }
        self.drop_script();
        self.forget_id();
        self.open_gate();
        self.bump();
    }
}
