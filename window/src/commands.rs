//! The commands the daemon sends on standard input and what the window does with them (moved from main.rs).

use std::io::{BufRead, Read};
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

use tauri::Manager;

use crate::protocol::{self, Command, Geom, Mode};
use crate::{
    ask_size_again, current_mode, event, has_size, place_geom, place_window, set_mode, unveil_after_frames, unveil_once, veil, LABEL, MODE_GEN, QUIET,
    QUIET_UNTIL, SETTLE_CAP, SHOW_GEN, SHOW_WAITS_SIZE, TARGET, VEIL, VEIL_SETTLE,
};

/// The rest of standard input. The end of it (the daemon is gone) ends the host.
pub(crate) fn read_commands(app: tauri::AppHandle) {
    let stdin = std::io::stdin();
    let mut lines = stdin.lock();
    loop {
        let mut line = String::new();
        match (&mut lines).take(protocol::MAX_LINE as u64 + 1).read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        match protocol::parse_line(&line) {
            Ok(Command::Quit) => break,
            Ok(Command::Open { .. }) => event(&serde_json::json!({"ev": "error", "error": "the window is open already"})),
            Ok(c) => {
                let h = app.clone();
                let _ = app.run_on_main_thread(move || apply(&h, c));
            }
            Err(e) => event(&serde_json::json!({"ev": "error", "error": e})),
        }
    }
    app.exit(0);
}

fn apply(app: &tauri::AppHandle, c: Command) {
    let Some(w) = app.get_webview_window(LABEL) else { return };
    match c {
        Command::Show => {
            let _ = w.show();
            if !VEIL.load(SeqCst) {
                let _ = w.set_focus();
                return;
            }
            // Still see-through: the page painted its layout, but the window may not have its new size yet. Wait for the size the
            // last `mode` asked for (the window's own size event) and for frames painted in it, at most `SETTLE_CAP`.
            let gen = SHOW_GEN.fetch_add(1, SeqCst) + 1;
            let timer = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(SETTLE_CAP);
                let h = timer.clone();
                let _ = timer.run_on_main_thread(move || unveil_once(&h, gen));
            });
            if has_size(&w) {
                unveil_after_frames(app, gen);
            } else {
                SHOW_WAITS_SIZE.store(true, SeqCst);
            }
        }
        Command::Hide => {
            let _ = w.hide();
        }
        Command::Mode { mode, place, veil: switch } => {
            // A switch of a shown window: see-through first, so no frame of the old layout is seen in the new size. A window that was
            // hidden is mapped (see-through) so its page can paint the new layout and say so.
            if switch {
                // A `show` still waiting for an older size is void: its timer and its frames must not lift this switch's veil.
                SHOW_GEN.fetch_add(1, SeqCst);
                SHOW_WAITS_SIZE.store(false, SeqCst);
                veil(&w, true);
                let _ = w.show();
            }
            *QUIET_UNTIL.lock().unwrap() = Some(Instant::now() + QUIET);
            let t = protocol::traits(mode);
            let _ = w.set_always_on_top(t.on_top);
            let _ = w.set_skip_taskbar(t.skip_taskbar);
            let _ = w.set_visible_on_all_workspaces(t.all_workspaces);
            let was = current_mode();
            set_mode(mode);
            let target = target_size(&w, mode, place);
            *TARGET.lock().unwrap() = target;
            let gen = MODE_GEN.fetch_add(1, SeqCst) + 1;
            let geometry = move |w: &tauri::WebviewWindow| {
                if mode != was {
                    let _ = w.unmaximize();
                }
                place_window(w, mode, place);
            };
            if switch {
                // The compositor needs a moment to make the window see-through; a resize in the same breath shows one frame of the old
                // layout in the new size (measured on a virtual display: 1 frame in about 200). The geometry follows after `VEIL_SETTLE`.
                let late = w.clone();
                glib::timeout_add_local_once(VEIL_SETTLE, move || {
                    if MODE_GEN.load(SeqCst) == gen {
                        geometry(&late);
                    }
                });
            } else {
                geometry(&w);
            }
            // The window manager sometimes drops the size when the minimum size changes in the same breath (measured: a main window
            // left at 560 wide for seconds after quick switches). The size is asked again until the window has it.
            let again = app.clone();
            std::thread::spawn(move || {
                for ms in [150u64, 100, 150, 250] {
                    std::thread::sleep(Duration::from_millis(ms));
                    let h = again.clone();
                    let _ = again.run_on_main_thread(move || ask_size_again(&h, gen));
                }
            });
        }
        Command::Open { .. } | Command::Quit => {}
    }
}

/// The inner size `place_window` asked for, physical pixels (the size event is compared with it).
fn target_size(w: &tauri::WebviewWindow, mode: Mode, place: Option<Geom>) -> Option<(u32, u32)> {
    match place_geom(w, mode, place) {
        Some(g) => Some((g.w, g.h)),
        None => {
            let (t, scale) = (protocol::traits(mode), w.scale_factor().unwrap_or(1.0));
            Some(((t.size.0 as f64 * scale).round() as u32, (t.size.1 as f64 * scale).round() as u32))
        }
    }
}

/// An `http` or `https` link the page wanted in a new window: the system browser, the address as one argument.
pub(crate) fn open_outside(link: &str) {
    let _ = std::process::Command::new("xdg-open").arg(link).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}
