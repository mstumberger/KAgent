//! `kagent-window`: KAgent's own window on Tauri 2 (shell.md section 10.11). A dumb host: the daemon starts it, writes the
//! address to open on its standard input (with the one-time ticket: never on the command line or in the environment) and
//! then tells it the mode, show, hide and quit, one JSON line each. The window is frameless and transparent, created
//! invisible, and goes nowhere but the daemon's origin (`policy.rs`). The page gets no Tauri command.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capability;
mod policy;
mod protocol;
mod webkit;

use std::io::{BufRead, Read, Write};

use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

use policy::{NewWindow, Origin};
use protocol::{Command, Geom, Mode};

const LABEL: &str = "main";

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
            let mut b = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External("about:blank".parse()?))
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
            if let Some(g) = place {
                b = b.position(g.x as f64, g.y as f64).inner_size(g.w as f64, g.h as f64);
            }
            let win = b.build()?;
            let page = url.clone();
            win.with_webview(move |pw| {
                let wv = pw.inner();
                webkit::configure(&wv, origin, mock_capture);
                webkit2gtk::WebViewExt::load_uri(&wv, &page);
            })?;
            let handle = app.handle().clone();
            std::thread::spawn(move || read_commands(handle));
            event(&serde_json::json!({"ev": "opened"}));
            Ok(())
        })
        .on_window_event(|window, ev| {
            // The window manager's close (Alt+F4) hides the window: the daemon owns its life.
            if let tauri::WindowEvent::CloseRequested { api, .. } = ev {
                api.prevent_close();
                let _ = window.hide();
                event(&serde_json::json!({"ev": "closeRequested"}));
            }
        })
        .run(tauri::generate_context!())
        .unwrap_or_else(|e| fail(&format!("tauri: {e}")));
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
            let _ = w.set_focus();
        }
        Command::Hide => {
            let _ = w.hide();
        }
        Command::Mode { mode, place } => {
            let t = protocol::traits(mode);
            let _ = w.set_always_on_top(t.on_top);
            let _ = w.set_skip_taskbar(t.skip_taskbar);
            let _ = w.set_visible_on_all_workspaces(t.all_workspaces);
            let _ = w.set_min_size(Some(tauri::LogicalSize::new(t.min.0 as f64, t.min.1 as f64)));
            match place {
                Some(g) => {
                    let _ = w.set_size(tauri::LogicalSize::new(g.w as f64, g.h as f64));
                    let _ = w.set_position(tauri::LogicalPosition::new(g.x as f64, g.y as f64));
                }
                None => {
                    let _ = w.set_size(tauri::LogicalSize::new(t.size.0 as f64, t.size.1 as f64));
                }
            }
        }
        Command::Open { .. } | Command::Quit => {}
    }
}

/// An `http` or `https` link the page wanted in a new window: the system browser, the address as one argument.
fn open_outside(link: &str) {
    let _ = std::process::Command::new("xdg-open").arg(link).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}
