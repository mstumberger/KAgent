//! `kagent-window`: KAgent's own window on Tauri 2 (shell.md section 10.11). A dumb host: the daemon starts it, writes the
//! address to open on its standard input (with the one-time ticket: never on the command line or in the environment) and
//! then tells it the mode, show, hide and quit, one JSON line each. The window is frameless and transparent, created
//! invisible, and goes nowhere but the daemon's origin (`policy.rs`). The page gets no Tauri command.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capability;
mod places;
mod policy;
mod protocol;
mod webkit;

use std::io::{BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::SeqCst};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gtk::prelude::WidgetExt;

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

use policy::{NewWindow, Origin};
use protocol::{Command, Geom, Mode};

const LABEL: &str = "main";

/// The mode the window is in now (0 widget, 1 main window), and whether it is see-through for a switch (shell.md section 10.13).
static MODE: AtomicU8 = AtomicU8::new(0);
static VEIL: AtomicBool = AtomicBool::new(false);
/// No place is reported before this moment: the moves and resizes a mode change causes are not the owner's.
static QUIET_UNTIL: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
/// After the last move or resize this long without another, the place is reported (so a drag is one line, not hundreds).
const SETTLE: Duration = Duration::from_millis(300);
const QUIET: Duration = Duration::from_millis(700);

fn set_mode(m: Mode) {
    MODE.store(if m == Mode::Full { 1 } else { 0 }, SeqCst);
}

fn current_mode() -> Mode {
    if MODE.load(SeqCst) == 1 { Mode::Full } else { Mode::Compact }
}

/// See-through or not, and deaf to the pointer while it is: a window that is kept mapped (so its page paints and says it is ready)
/// but must not be seen yet. Hiding it would stop the page's frames.
fn veil(w: &tauri::WebviewWindow, on: bool) {
    VEIL.store(on, SeqCst);
    if let Ok(g) = w.gtk_window() {
        g.set_opacity(if on { 0.0 } else { 1.0 });
        // The pointer shape can be set only once the window has a GDK window (it has not before its first `show`).
        if g.window().is_none() {
            return;
        }
    }
    let _ = w.set_ignore_cursor_events(on);
}

/// The monitors' usable areas, the primary one first.
fn monitors(w: &tauri::WebviewWindow) -> Vec<places::Rect> {
    let rect = |m: &tauri::window::Monitor| {
        let a = m.work_area();
        Geom { x: a.position.x, y: a.position.y, w: a.size.width, h: a.size.height }
    };
    let mut all: Vec<places::Rect> = w.available_monitors().unwrap_or_default().iter().map(rect).collect();
    if let Some(p) = w.primary_monitor().ok().flatten().map(|m| rect(&m)) {
        all.retain(|r| *r != p);
        all.insert(0, p);
    }
    all
}

/// Put the window where `place` says (made visible by `places::fit`), or at the mode's default spot.
fn place_window(w: &tauri::WebviewWindow, mode: Mode, place: Option<Geom>) {
    let t = protocol::traits(mode);
    let _ = w.set_min_size(Some(tauri::LogicalSize::new(t.min.0 as f64, t.min.1 as f64)));
    let mons = monitors(w);
    let g = match place {
        Some(g) => Some(places::fit(g, &mons, t.min)),
        None => mons.first().map(|a| places::default_place(mode, *a)),
    };
    match g {
        Some(g) => {
            let _ = w.set_size(tauri::PhysicalSize::new(g.w, g.h));
            let _ = w.set_position(tauri::PhysicalPosition::new(g.x, g.y));
        }
        None => {
            let _ = w.set_size(tauri::LogicalSize::new(t.size.0 as f64, t.size.1 as f64));
        }
    }
}

/// One line to the daemon (standard output). Never an address: it may hold the ticket.
pub(crate) fn event(v: &serde_json::Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

fn fail(why: &str) -> ! {
    event(&serde_json::json!({"ev": "error", "error": why}));
    std::process::exit(2)
}

/// The first line of standard input: what to open. Read before anything else runs.
fn read_open() -> (String, Mode, Option<Geom>, String) {
    let mut first = String::new();
    let _ = std::io::stdin().lock().take(protocol::MAX_LINE as u64 + 1).read_line(&mut first);
    match protocol::parse_line(&first) {
        Ok(Command::Open { url, mode, place, data_dir }) => (url, mode, place, data_dir),
        Ok(_) => fail("the first line must be the open command"),
        Err(e) => fail(&e),
    }
}

fn main() {
    let (url, mode, place, data_dir) = read_open();
    let origin = match Origin::of_daemon(&url) {
        Ok(o) => o,
        Err(e) => fail(&e),
    };
    // A debug build may use WebKit's fake microphone (the checks without hardware); a release build never does.
    let mock_capture = cfg!(debug_assertions) && std::env::var_os("KAGENT_WINDOW_MOCK_CAPTURE").is_some();
    let capability = capability::page(&origin);
    let nav_origin = origin.clone();
    let new_origin = origin.clone();
    tauri::Builder::default()
        .setup(move |app| {
            // The page's five window commands, for the daemon's origin only (capability.rs).
            app.add_capability(capability.as_str())?;
            let t = protocol::traits(mode);
            // The first page is empty: the media settings and the permission handler are in place before the daemon's page loads.
            let b = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External("about:blank".parse()?))
                .title("KAgent")
                .inner_size(t.size.0 as f64, t.size.1 as f64)
                .min_inner_size(t.min.0 as f64, t.min.1 as f64)
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .visible(false)
                .always_on_top(t.on_top)
                .skip_taskbar(t.skip_taskbar)
                .visible_on_all_workspaces(t.all_workspaces)
                .devtools(false)
                .data_directory(data_dir.into())
                .on_navigation(move |u| policy::navigation_allowed(&nav_origin, u.as_str()))
                .on_new_window(move |u, _| {
                    if let NewWindow::OpenOutside(link) = policy::new_window(&new_origin, u.as_str()) {
                        open_outside(&link);
                    }
                    tauri::webview::NewWindowResponse::Deny
                });
            let win = b.build()?;
            set_mode(mode);
            place_window(&win, mode, place);
            // Mapped, but see-through until the page says it painted (the daemon then sends `show`): an unmapped WebKit window
            // draws nothing and runs no frames, so its page could never say it (shell.md section 10.13).
            veil(&win, true);
            win.show()?;
            veil(&win, true);
            let page = url.clone();
            win.with_webview(move |pw| {
                let wv = pw.inner();
                webkit::configure(&wv, origin, mock_capture);
                webkit2gtk::WebViewExt::load_uri(&wv, &page);
            })?;
            let handle = app.handle().clone();
            let (tx, rx) = mpsc::channel::<()>();
            let reporter = handle.clone();
            std::thread::spawn(move || report_places(reporter, rx));
            *CHANGED.lock().unwrap() = Some(tx);
            std::thread::spawn(move || read_commands(handle));
            event(&serde_json::json!({"ev": "opened"}));
            Ok(())
        })
        .on_window_event(|window, ev| match ev {
            // The window manager's close (Alt+F4) hides the window: the daemon owns its life.
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = window.hide();
                event(&serde_json::json!({"ev": "closeRequested"}));
            }
            tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                if let Some(tx) = CHANGED.lock().unwrap().as_ref() {
                    let _ = tx.send(());
                }
            }
            _ => {}
        })
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| fail(&format!("tauri: {e}")));
}

/// Told by every move and resize of the window.
static CHANGED: std::sync::Mutex<Option<mpsc::Sender<()>>> = std::sync::Mutex::new(None);

/// Report where the window is once it has been still for `SETTLE`, never while it is see-through, hidden or just switched.
fn report_places(app: tauri::AppHandle, rx: mpsc::Receiver<()>) {
    loop {
        if rx.recv().is_err() {
            return;
        }
        loop {
            match rx.recv_timeout(SETTLE) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        let Some(w) = app.get_webview_window(LABEL) else { continue };
        let quiet = QUIET_UNTIL.lock().unwrap().is_some_and(|t| Instant::now() < t);
        if VEIL.load(SeqCst) || quiet || !w.is_visible().unwrap_or(false) {
            continue;
        }
        if let (Ok(p), Ok(s), Ok(max)) = (w.outer_position(), w.outer_size(), w.is_maximized()) {
            event(&protocol::place_event(current_mode(), Geom { x: p.x, y: p.y, w: s.width, h: s.height }, max));
        }
    }
}

/// The rest of standard input. The end of it (the daemon is gone) ends the host.
fn read_commands(app: tauri::AppHandle) {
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
            veil(&w, false);
            let _ = w.set_focus();
        }
        Command::Hide => {
            let _ = w.hide();
        }
        Command::Mode { mode, place, veil: switch } => {
            // A switch of a shown window: see-through first, so no frame of the old layout is seen in the new size. A window that was
            // hidden is mapped (see-through) so its page can paint the new layout and say so.
            if switch {
                veil(&w, true);
                let _ = w.show();
            }
            *QUIET_UNTIL.lock().unwrap() = Some(Instant::now() + QUIET);
            let t = protocol::traits(mode);
            let _ = w.set_always_on_top(t.on_top);
            let _ = w.set_skip_taskbar(t.skip_taskbar);
            let _ = w.set_visible_on_all_workspaces(t.all_workspaces);
            if mode != current_mode() {
                let _ = w.unmaximize();
            }
            set_mode(mode);
            place_window(&w, mode, place);
        }
        Command::Open { .. } | Command::Quit => {}
    }
}

/// An `http` or `https` link the page wanted in a new window: the system browser, the address as one argument.
fn open_outside(link: &str) {
    let _ = std::process::Command::new("xdg-open").arg(link).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}
