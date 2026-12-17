//! Security (shell.md section 10.11): the window goes nowhere but the daemon. Every decision here is pure and tested; the
//! glue in `webkit.rs` and `main.rs` only asks these functions.
//!
//! - The address the daemon opens must be `http://127.0.0.1:<port>/...`; its origin is the only one the window shows.
//! - A navigation to any other origin is refused. Allowed besides the origin: `about:blank` (the empty first page) and
//!   `about:srcdoc` (the frames of the inline widgets). A `blob:` address of the daemon's origin is that origin (the page's
//!   downloads); a `blob:` of any other origin is not.
//! - A new window is never opened. An `http` or `https` link that asks for one is handed to the system browser.
//! - The microphone is allowed for the daemon's origin only; every other permission (camera, screen, location,
//!   notifications, device lists, pointer lock, media keys, storage access) is denied.

use url::Url;

/// The daemon's origin, `http://127.0.0.1:<port>`, taken from the address it asked to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin(String);

impl Origin {
    /// Accepts only `http://127.0.0.1:<port>` addresses with no user or password. Errors never quote the address (it holds
    /// the ticket).
    pub fn of_daemon(address: &str) -> Result<Origin, String> {
        let u = Url::parse(address).map_err(|_| "the address is not a URL".to_string())?;
        if u.scheme() != "http" || u.host_str() != Some("127.0.0.1") || u.port().is_none() || !u.username().is_empty() || u.password().is_some() {
            return Err("the window opens only http://127.0.0.1:<port>".into());
        }
        Ok(Origin(u.origin().ascii_serialization()))
    }

    /// `http://127.0.0.1:<port>`, no trailing slash.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `address` is on this origin.
    pub fn holds(&self, address: &str) -> bool {
        Url::parse(address).is_ok_and(|u| u.origin().ascii_serialization() == self.0)
    }
}

/// A navigation of the window or of a frame in it (a link, a script, a form, a redirect).
pub fn navigation_allowed(origin: &Origin, address: &str) -> bool {
    matches!(address, "about:blank" | "about:srcdoc") || origin.holds(address)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewWindow {
    Refuse,
    /// Refused here, and the link opens in the system browser.
    OpenOutside(String),
}

/// `window.open`, a `target=_blank` link: never a second window of the host.
pub fn new_window(origin: &Origin, address: &str) -> NewWindow {
    match Url::parse(address) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && !origin.holds(address) && u.username().is_empty() && u.password().is_none() => NewWindow::OpenOutside(u.to_string()),
        _ => NewWindow::Refuse,
    }
}

/// What the page asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// `getUserMedia({audio})` with no video.
    Microphone,
    /// Any request that includes a camera or the screen.
    Camera,
    /// Location, notifications, device lists, pointer lock, media keys, storage access, and anything new.
    Other,
}

/// Allowed only for the microphone, and only while the page is on the daemon's origin.
pub fn allow(origin: &Origin, page: &str, asked: Permission) -> bool {
    asked == Permission::Microphone && origin.holds(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn daemon() -> Origin {
        Origin::of_daemon("http://127.0.0.1:7878/?app&compact#ticket=00ff").unwrap()
    }

    #[test]
    fn only_the_daemons_loopback_address_is_opened() {
        assert_eq!(daemon(), Origin("http://127.0.0.1:7878".into()));
        for bad in ["https://127.0.0.1:7878/", "http://localhost:7878/", "http://127.0.0.1/", "http://example.com:7878/", "http://u:p@127.0.0.1:7878/", "file:///etc/passwd", "javascript:alert(1)", "not a url"] {
            let e = Origin::of_daemon(bad).unwrap_err();
            assert!(!e.contains("7878") && !e.contains("passwd"), "the error does not quote the address: {e}");
        }
        let e = Origin::of_daemon("http://127.0.0.1/#ticket=0123456789abcdef").unwrap_err();
        assert!(!e.contains("0123456789abcdef"));
    }

    #[test]
    fn navigation_stays_on_the_daemons_origin() {
        let o = daemon();
        for ok in ["http://127.0.0.1:7878/", "http://127.0.0.1:7878/settings?x=1#view=y", "about:blank", "about:srcdoc", "blob:http://127.0.0.1:7878/0f1e"] {
            assert!(navigation_allowed(&o, ok), "{ok}");
        }
        for bad in ["https://example.com/", "http://127.0.0.1:7879/", "http://localhost:7878/", "https://127.0.0.1:7878/", "file:///home/", "data:text/html,hi", "javascript:alert(1)", "blob:null/0f1e", "blob:https://example.com/0f1e", "about:config", ""] {
            assert!(!navigation_allowed(&o, bad), "{bad}");
        }
    }

    #[test]
    fn no_new_window_and_web_links_go_to_the_system_browser() {
        let o = daemon();
        assert_eq!(new_window(&o, "https://example.com/a?b#c"), NewWindow::OpenOutside("https://example.com/a?b#c".into()));
        assert_eq!(new_window(&o, "http://example.com/"), NewWindow::OpenOutside("http://example.com/".into()));
        for refused in ["http://127.0.0.1:7878/?app", "file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "about:blank", "mailto:a@b.c", "https://user:pw@example.com/", "x"] {
            assert_eq!(new_window(&o, refused), NewWindow::Refuse, "{refused}");
        }
    }

    #[test]
    fn the_microphone_for_the_daemons_page_only_and_nothing_else() {
        let o = daemon();
        assert!(allow(&o, "http://127.0.0.1:7878/?app", Permission::Microphone));
        assert!(!allow(&o, "http://127.0.0.1:7878/?app", Permission::Camera));
        assert!(!allow(&o, "http://127.0.0.1:7878/?app", Permission::Other));
        for elsewhere in ["https://example.com/", "about:blank", "http://127.0.0.1:9999/", ""] {
            assert!(!allow(&o, elsewhere, Permission::Microphone), "{elsewhere}");
        }
    }
}
