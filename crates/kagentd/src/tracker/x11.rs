//! The focused window over one kept X11 connection instead of two `xprop` programs per sample (docs/specs/footprint.md section 4, R3).
//! It reads what `xprop -root _NET_ACTIVE_WINDOW` and `xprop -id <id> _NET_WM_NAME WM_NAME WM_CLASS _NET_WM_PID` printed.

use std::sync::Mutex;

use kagent_core::platform::active::Focused;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

struct Conn {
    conn: RustConnection,
    root: u32,
    active: Atom,
    net_wm_name: Atom,
    utf8: Atom,
    wm_pid: Atom,
}

static CONN: Mutex<Option<Conn>> = Mutex::new(None);

fn atom(conn: &RustConnection, name: &str) -> Option<Atom> {
    Some(conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom)
}

fn connect() -> Option<Conn> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    Some(Conn { root, active: atom(&conn, "_NET_ACTIVE_WINDOW")?, net_wm_name: atom(&conn, "_NET_WM_NAME")?, utf8: atom(&conn, "UTF8_STRING")?, wm_pid: atom(&conn, "_NET_WM_PID")?, conn })
}

fn property(c: &Conn, window: u32, property: Atom, kind: Atom, long: u32) -> Option<Vec<u8>> {
    let r = c.conn.get_property(false, window, property, kind, 0, long).ok()?.reply().ok()?;
    (r.value_len > 0).then_some(r.value)
}

/// The text of a string property, up to its first NUL (a window name is one string).
fn first_string(v: &[u8]) -> String {
    String::from_utf8_lossy(v.split(|b| *b == 0).next().unwrap_or_default()).into_owned()
}

/// The properties of a window as `xprop` shows them, to the same `Focused` as `parse_xprop_props`: the title is `_NET_WM_NAME`, else
/// `WM_NAME`; the class is the last string of `WM_CLASS` (`inst\0Class\0`); the pid is `_NET_WM_PID`.
pub fn focused_from(net_wm_name: Option<&[u8]>, wm_name: Option<&[u8]>, wm_class: Option<&[u8]>, pid: Option<&[u8]>) -> Focused {
    let title = net_wm_name.map(first_string).filter(|t| !t.is_empty()).or_else(|| wm_name.map(first_string)).unwrap_or_default();
    let class = wm_class.and_then(|c| c.split(|b| *b == 0).rfind(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned())).unwrap_or_default();
    let pid = pid.and_then(|p| p.get(..4)).map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0);
    Focused { class, title, pid }
}

fn read(c: &Conn) -> Option<Option<Focused>> {
    let active = property(c, c.root, c.active, AtomEnum::WINDOW.into(), 1)?;
    let id = u32::from_ne_bytes(active.get(..4)?.try_into().ok()?);
    if id == 0 {
        return Some(None);
    }
    let net = property(c, id, c.net_wm_name, c.utf8, 1024);
    let name = property(c, id, AtomEnum::WM_NAME.into(), AtomEnum::ANY.into(), 1024);
    let class = property(c, id, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), 1024);
    let pid = property(c, id, c.wm_pid, AtomEnum::CARDINAL.into(), 1);
    Some(Some(focused_from(net.as_deref(), name.as_deref(), class.as_deref(), pid.as_deref())))
}

/// The focused window of this X11 session. `None`: the connection or the properties could not be read (the caller falls back to
/// `xprop`); `Some(None)`: no window has the focus. The connection is made once and dropped when a read fails.
pub fn focused_window() -> Option<Option<Focused>> {
    let mut slot = CONN.lock().ok()?;
    if slot.is_none() {
        *slot = connect();
    }
    let got = slot.as_ref().and_then(read);
    if got.is_none() {
        *slot = None;
    }
    got
}

/// The ids (`0x5200078`, as `xprop` prints them) of the window manager's client list.
fn client_list(c: &Conn) -> Option<Vec<u32>> {
    let list_atom = atom(&c.conn, "_NET_CLIENT_LIST")?;
    let v = property(c, c.root, list_atom, AtomEnum::WINDOW.into(), 4096).unwrap_or_default();
    Some(v.as_chunks::<4>().0.iter().map(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]])).collect())
}

/// Whether the strings of a `WM_CLASS` value hold `class` (what the `xprop` output's `"class"` test looked for).
pub fn class_matches(wm_class: &[u8], class: &str) -> bool {
    wm_class.split(|b| *b == 0).any(|s| s == class.as_bytes())
}

/// The first client window whose `WM_CLASS` names `class`, in one connection and without a program per window. `None`: the
/// connection failed (the caller falls back to `xprop`); `Some(None)`: no such window.
pub fn client_with_class(class: &str) -> Option<Option<String>> {
    let mut slot = CONN.lock().ok()?;
    if slot.is_none() {
        *slot = connect();
    }
    let found = slot.as_ref().and_then(|c| {
        let ids = client_list(c)?;
        Some(ids.into_iter().find(|id| property(c, *id, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), 1024).is_some_and(|v| class_matches(&v, class))).map(|id| format!("{id:#x}")))
    });
    if found.is_none() {
        *slot = None;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::platform::active::parse_xprop_props;

    /// What `xprop` printed for a VS Code window (recorded).
    const PROPS: &str = "_NET_WM_NAME(UTF8_STRING) = \"main.rs - KAgent - Visual Studio Code\"\nWM_NAME(STRING) = \"main.rs - KAgent\"\nWM_CLASS(STRING) = \"code\", \"Code\"\n_NET_WM_PID(CARDINAL) = 31337\n";
    /// A window with only the old-style name and no pid.
    const OLD_STYLE: &str = "_NET_WM_NAME:  not found.\nWM_NAME(STRING) = \"xterm\"\nWM_CLASS(STRING) = \"xterm\", \"XTerm\"\n_NET_WM_PID:  not found.\n";

    #[test]
    fn the_properties_give_what_xprop_gave() {
        let new = focused_from(Some("main.rs - KAgent - Visual Studio Code".as_bytes()), Some(b"main.rs - KAgent"), Some(b"code\0Code\0"), Some(&31337u32.to_ne_bytes()));
        assert_eq!(new, parse_xprop_props(PROPS));
        assert_eq!(new.class, "Code");
        let old = focused_from(None, Some(b"xterm"), Some(b"xterm\0XTerm\0"), None);
        assert_eq!(old, parse_xprop_props(OLD_STYLE));
        assert_eq!(old.pid, 0);
    }

    #[test]
    fn the_window_class_test_is_the_one_the_xprop_output_had() {
        // xprop: WM_CLASS(STRING) = "brave-browser", "Brave-browser" and the old test was `contains("\"{CLASS}\"")`.
        assert!(class_matches(b"brave-browser\0Brave-browser\0", "Brave-browser"));
        assert!(!class_matches(b"brave-browser\0Brave-browser\0", "Brave"), "a whole string, as the quotes made it");
        assert!(!class_matches(b"", "x"));
    }

    #[test]
    fn a_title_with_non_ascii_text_and_an_empty_name() {
        let f = focused_from(Some("Čas - KAgent".as_bytes()), None, Some(b"konsole\0konsole\0"), None);
        assert_eq!(f.title, "Čas - KAgent");
        assert_eq!(focused_from(Some(b""), Some(b"fallback"), None, None).title, "fallback", "an empty _NET_WM_NAME falls back to WM_NAME");
        assert_eq!(focused_from(None, None, None, None), Focused::default());
    }
}
