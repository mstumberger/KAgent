//! The focused window and the idle time, per desktop and session type (time-tracker.md section 2).
//! X11 (any desktop): `xprop` and `xprintidle`. GNOME on Wayland: the Window Calls extension and
//! Mutter's idle monitor. Any other Wayland session cannot tell which window has the focus: that is
//! `Err`, never a guess. The commands run niced, because they run every few seconds. Parsers are
//! pure and tested with real output.

use super::desktop::{gdbus_string, parse_window_calls};
use super::{desktop, wayland, Desktop};
use crate::tool::ToolContext;
use crate::tools::exec::exec;
use crate::tools::xdg::which;

/// The focused window: its application class, its title and its process.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Focused {
    pub class: String,
    pub title: String,
    pub pid: u32,
}

/// How a session can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    /// `xprop` and `xprintidle`.
    X11,
    /// Window Calls and Mutter's idle monitor.
    GnomeWayland,
    /// Neither: a Wayland session of another desktop.
    None,
}

/// Which reader a session needs: pure, so it is tested for every desktop and session type.
pub fn reader_for(desktop: Desktop, wayland: bool) -> Reader {
    match (wayland, desktop) {
        (false, _) => Reader::X11,
        (true, Desktop::Gnome) => Reader::GnomeWayland,
        (true, _) => Reader::None,
    }
}

/// The reader of this session.
pub fn reader() -> Reader {
    reader_for(desktop(), wayland())
}

/// Why a session cannot be read, for the page ("not available on this session").
pub fn why_none(desktop: Desktop) -> String {
    format!("not available on this session: a Wayland session of {} does not tell which window has the focus", match desktop {
        Desktop::Kde => "KDE",
        Desktop::Gnome => "GNOME",
        Desktop::Other => "this desktop",
    })
}

/// `_NET_ACTIVE_WINDOW(WINDOW): window id # 0x5200078` -> `0x5200078`; the desktop with no window is `0x0`.
pub fn parse_active_id(out: &str) -> Option<String> {
    out.split('#').nth(1).map(|x| x.trim().to_string()).filter(|x| x.starts_with("0x") && x != "0x0")
}

/// The quoted strings of an xprop value (`"a", "b"`), with `\"` and `\\` undone.
pub fn quoted(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match (&mut cur, c) {
            (None, '"') => cur = Some(String::new()),
            (Some(s), '\\') => {
                if let Some(n) = chars.next() {
                    s.push(n);
                }
            }
            (Some(_), '"') => out.extend(cur.take()),
            (Some(s), c) => s.push(c),
            (None, _) => {}
        }
    }
    out
}

/// The answer of `xprop -id <id> _NET_WM_NAME WM_NAME WM_CLASS _NET_WM_PID`.
pub fn parse_xprop_props(out: &str) -> Focused {
    let line = |key: &str| out.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_once('=')).map(|(_, v)| v.trim().to_string());
    let title = line("_NET_WM_NAME").map(|v| quoted(&v)).and_then(|v| v.into_iter().next()).or_else(|| line("WM_NAME").map(|v| quoted(&v)).and_then(|v| v.into_iter().next())).unwrap_or_default();
    // WM_CLASS is the instance then the class: `"konsole", "konsole"`; the class names the application.
    let class = line("WM_CLASS").map(|v| quoted(&v)).and_then(|v| v.last().cloned()).unwrap_or_default();
    let pid = line("_NET_WM_PID").and_then(|v| v.parse().ok()).unwrap_or(0);
    Focused { class, title, pid }
}

/// `xprintidle` prints the milliseconds since the last input.
pub fn parse_xprintidle(out: &str) -> Option<u64> {
    out.trim().parse::<u64>().ok().map(|ms| ms / 1000)
}

/// `gdbus call ... GetIdletime` prints `(uint64 5000,)`.
pub fn parse_mutter_idle(out: &str) -> Option<u64> {
    let inner = out.trim().strip_prefix('(')?.strip_suffix(",)")?;
    inner.strip_prefix("uint64 ").unwrap_or(inner).trim().parse::<u64>().ok().map(|ms| ms / 1000)
}

fn nice(argv: &[&str]) -> Vec<String> {
    ["nice", "-n", "19"].iter().chain(argv.iter()).map(|s| s.to_string()).collect()
}

/// The window that has the focus: `Ok(None)` when none has (an empty desktop), `Err` with the reason when this session cannot say.
pub async fn focused_window(ctx: &ToolContext) -> Result<Option<Focused>, String> {
    match reader() {
        Reader::None => Err(why_none(desktop())),
        Reader::X11 => {
            if which("xprop").is_none() {
                return Err(format!("xprop is needed to read the focused window ({})", super::install_cmd("x11-utils")));
            }
            let root = exec(ctx, &nice(&["xprop", "-root", "_NET_ACTIVE_WINDOW"])).run().await.map_err(|e| e.to_string())?;
            let Some(id) = parse_active_id(&root.stdout) else { return Ok(None) };
            let props = exec(ctx, &nice(&["xprop", "-id", &id, "_NET_WM_NAME", "WM_NAME", "WM_CLASS", "_NET_WM_PID"])).run().await.map_err(|e| e.to_string())?;
            Ok(Some(parse_xprop_props(&props.stdout)))
        }
        Reader::GnomeWayland => {
            let argv = nice(&["gdbus", "call", "--session", "--dest", "org.gnome.Shell", "--object-path", "/org/gnome/Shell/Extensions/Windows", "--method", "org.gnome.Shell.Extensions.Windows.List"]);
            let r = exec(ctx, &argv).run().await.map_err(|e| e.to_string())?;
            let Some(json) = r.success().then(|| gdbus_string(&r.stdout)).flatten() else { return Err(super::desktop::no_backend_hint()) };
            Ok(parse_window_calls(&json).into_iter().find(|w| w.focus).map(|w| Focused { class: w.class, title: w.title, pid: w.pid }))
        }
    }
}

/// Seconds since the last keyboard or mouse input, or why it cannot be read.
pub async fn idle_seconds(ctx: &ToolContext) -> Result<u64, String> {
    match reader() {
        Reader::None => Err(why_none(desktop())),
        Reader::X11 => {
            if which("xprintidle").is_none() {
                return Err(format!("xprintidle is needed to see when you are away ({})", super::install_cmd("xprintidle")));
            }
            let r = exec(ctx, &nice(&["xprintidle"])).run().await.map_err(|e| e.to_string())?;
            parse_xprintidle(&r.stdout).ok_or_else(|| "xprintidle gave no number".to_string())
        }
        Reader::GnomeWayland => {
            let argv = nice(&["gdbus", "call", "--session", "--dest", "org.gnome.Mutter.IdleMonitor", "--object-path", "/org/gnome/Mutter/IdleMonitor/Core", "--method", "org.gnome.Mutter.IdleMonitor.GetIdletime"]);
            let r = exec(ctx, &argv).run().await.map_err(|e| e.to_string())?;
            parse_mutter_idle(&r.stdout).ok_or_else(|| "Mutter's idle monitor gave no number".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROPS: &str = "_NET_WM_NAME(UTF8_STRING) = \"main.rs - KAgent - Visual Studio Code\"\nWM_NAME(STRING) = \"main.rs - KAgent\"\nWM_CLASS(STRING) = \"code\", \"Code\"\n_NET_WM_PID(CARDINAL) = 31337\n";

    #[test]
    fn the_active_window_id_of_xprop() {
        assert_eq!(parse_active_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x5200078").as_deref(), Some("0x5200078"));
        assert_eq!(parse_active_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x0"), None);
        assert_eq!(parse_active_id("_NET_ACTIVE_WINDOW:  not found."), None);
    }

    #[test]
    fn the_properties_of_xprop_with_a_title_that_has_quotes_and_a_missing_name() {
        assert_eq!(parse_xprop_props(PROPS), Focused { class: "Code".into(), title: "main.rs - KAgent - Visual Studio Code".into(), pid: 31337 });
        let quoted_title = "_NET_WM_NAME(UTF8_STRING) = \"say \\\"hi\\\" - Konsole\"\nWM_CLASS(STRING) = \"konsole\", \"konsole\"\n_NET_WM_PID(CARDINAL) = 7\n";
        assert_eq!(parse_xprop_props(quoted_title).title, "say \"hi\" - Konsole");
        let old = "_NET_WM_NAME:  not found.\nWM_NAME(STRING) = \"xterm\"\nWM_CLASS(STRING) = \"xterm\", \"XTerm\"\n_NET_WM_PID:  not found.\n";
        assert_eq!(parse_xprop_props(old), Focused { class: "XTerm".into(), title: "xterm".into(), pid: 0 });
    }

    #[test]
    fn idle_times() {
        assert_eq!(parse_xprintidle("183000\n"), Some(183));
        assert_eq!(parse_xprintidle("Can't open display"), None);
        assert_eq!(parse_mutter_idle("(uint64 5000,)\n"), Some(5));
        assert_eq!(parse_mutter_idle("Error: GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown"), None);
    }

    #[test]
    fn which_sessions_can_be_read() {
        assert_eq!(reader_for(Desktop::Kde, false), Reader::X11);
        assert_eq!(reader_for(Desktop::Gnome, false), Reader::X11);
        assert_eq!(reader_for(Desktop::Other, false), Reader::X11);
        assert_eq!(reader_for(Desktop::Gnome, true), Reader::GnomeWayland);
        assert_eq!(reader_for(Desktop::Kde, true), Reader::None);
        assert_eq!(reader_for(Desktop::Other, true), Reader::None);
        assert!(why_none(Desktop::Kde).contains("not available on this session"));
    }
}
