//! The window says it wants no decorations, in every mode (shell.md section 10.9). KWin checks the border again whenever the
//! window loses its X shape (the browser clears it on focus, move and resize), and with a Motif hint that asks for decorations
//! the border came back whatever a script had set. With "no decorations" in the hint KWin finds no border each time it looks.
//! One X request in the daemon's own process; no program is started.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, PropMode};
use x11rb::wrapper::ConnectionExt as _;

/// `_MOTIF_WM_HINTS`: flags (2: the decorations field is set), functions, decorations (0: none), input mode, status.
pub const MOTIF_NO_DECORATIONS: [u32; 5] = [2, 0, 0, 0, 0];

/// Write the hint on the window (hex id, as the daemon keeps it). A test never writes to the desktop it runs on.
pub fn no_decorations(window_hex: &str) {
    if cfg!(test) {
        return;
    }
    let Ok(id) = u32::from_str_radix(window_hex.trim_start_matches("0x"), 16) else { return };
    let _ = write(id);
}

fn write(id: u32) -> Option<()> {
    let (conn, _) = x11rb::connect(None).ok()?;
    let atom = conn.intern_atom(false, b"_MOTIF_WM_HINTS").ok()?.reply().ok()?.atom;
    conn.change_property32(PropMode::REPLACE, id, atom, atom, &MOTIF_NO_DECORATIONS).ok()?;
    conn.flush().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hint_asks_for_no_decorations() {
        assert_eq!(MOTIF_NO_DECORATIONS[0] & 2, 2, "the decorations field is set");
        assert_eq!(MOTIF_NO_DECORATIONS[2], 0, "and it says none");
    }
}
