//! Putting the window into a mode: the KWin script on KDE, `wmctrl` and `xdotool` elsewhere (`AppWindows::apply`).

use kagent_core::platform::{desktop, Desktop};
use kagent_core::tools::exec::exec;

use super::*;

impl AppWindows {
    pub(super) async fn screen_size(&self) -> (u32, u32) {
        // Size of the X screen; good enough for a default place the user can drag elsewhere.
        let r = exec(&ctx(), &["xdpyinfo"]).run().await.map(|r| r.stdout).unwrap_or_default();
        r.lines()
            .find_map(|l| l.trim().strip_prefix("dimensions:"))
            .and_then(|d| d.split_whitespace().next())
            .and_then(|d| d.split_once('x'))
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .unwrap_or((1920, 1080))
    }

    pub(super) async fn apply(&self, mode: Mode, place: Place) {
        // The widget is never maximized (its script restores the window first: `layout.rs`).
        if mode == Mode::Compact {
            self.set_maximized(false);
        }
        // The Tauri host is told the mode on its standard input (shell.md section 10.11); no KWin script, no X request.
        if self.tauri_running() {
            self.apply_tauri(mode, place).await;
            return;
        }
        // A test never changes the desktop it runs on.
        if cfg!(test) {
            return;
        }
        let c = ctx();
        if desktop() == Desktop::Kde {
            // One script for the mode's properties and the geometry; the daemon goes on as soon as KWin ran it (shell.md section 10.9).
            let _ = super::watch::run_now(std::sync::Arc::new(super::watch::Live), kwin_mode_script(mode, place)).await;
            self.say_frameless(mode).await;
            return;
        }
        let (sw, sh) = self.screen_size().await;
        let geom = match (place, mode) {
            (Place::At(g), _) => Some(g),
            (Place::Default, Mode::Compact) => Some(default_compact(sw, sh)),
            (Place::Default, Mode::Full) => Some(centered_full(sw, sh)),
            _ => None,
        };
        let Some(id) = self.window_id().await else { return };
        // Other window managers: the Motif hint is the common way to ask for no decorations.
        if mode != Mode::Hidden {
            super::frameless::no_decorations(&id);
        }
        match mode {
            Mode::Hidden => {
                let _ = exec(&c, &["xdotool", "windowminimize", &id]).run().await;
            }
            m => {
                let state = if m == Mode::Compact { "add,above,sticky" } else { "remove,above,sticky" };
                let _ = exec(&c, &["wmctrl", "-i", "-r", &id, "-b", state]).run().await;
                if let Some(g) = geom {
                    let _ = exec(&c, &["wmctrl".to_string(), "-i".into(), "-r".into(), id.clone(), "-e".into(), format!("0,{},{},{},{}", g.x, g.y, g.w, g.h)]).run().await;
                }
                let _ = exec(&c, &["wmctrl", "-i", "-a", &id]).run().await;
            }
        }
    }

    /// The window asks for no decorations (shell.md section 10.9): KWin reads the hint each time it checks the border.
    pub(super) async fn say_frameless(&self, mode: Mode) {
        if mode == Mode::Hidden || cfg!(test) {
            return;
        }
        if let Some(id) = self.window_id().await {
            super::frameless::no_decorations(&id);
        }
    }
}
