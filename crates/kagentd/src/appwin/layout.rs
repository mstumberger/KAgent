//! The pure parts of the app window (tested without a desktop): the parser of `xwininfo`,
//! drag and resize geometry, the browser's argv, the KWin scripts, default
//! placements and the microphone grant in the app profile.

use std::path::Path;

use super::{class, Geom, Mode, COMPACT, FULL};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragKind {
    Move,
    /// Resize from an edge or corner: which sides move.
    Resize { left: bool, right: bool, top: bool, bottom: bool },
}

impl DragKind {
    /// `"n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw"` (bottom-right when unknown).
    pub fn resize_from(edge: &str) -> Self {
        let e = if edge.is_empty() { "se" } else { edge };
        DragKind::Resize { left: e.contains('w'), right: e.contains('e'), top: e.contains('n'), bottom: e.contains('s') }
    }
}

/// New geometry for a resize drag by (dx, dy) from `g0`, keeping the opposite sides
/// fixed and the window at least `min` in size (pure, tested).
pub fn resized(g0: Geom, dx: i32, dy: i32, kind: DragKind, min: (u32, u32)) -> Geom {
    let DragKind::Resize { left, right, top, bottom } = kind else { return g0 };
    let (mut x, mut y, mut w, mut h) = (g0.x, g0.y, g0.w as i32, g0.h as i32);
    if right {
        w = g0.w as i32 + dx;
    }
    if left {
        w = g0.w as i32 - dx;
    }
    if bottom {
        h = g0.h as i32 + dy;
    }
    if top {
        h = g0.h as i32 - dy;
    }
    w = w.clamp(min.0 as i32, 7000);
    h = h.clamp(min.1 as i32, 5000);
    if left {
        x = g0.x + g0.w as i32 - w;
    }
    if top {
        y = g0.y + g0.h as i32 - h;
    }
    Geom { x, y, w: w as u32, h: h as u32 }
}

/// The window's address: `app` marks KAgent's own window (tray voice commands target it even when hidden),
/// `query` is the layout and more (`compact&listen=<marker>`), the fragment the one-time ticket and `hash`.
pub fn window_url(port: u16, query: &str, ticket: &str, hash: &str) -> String {
    let mut url = format!("http://127.0.0.1:{port}/?app");
    if !query.is_empty() {
        url.push('&');
        url.push_str(query);
    }
    url.push_str(&format!("#ticket={ticket}"));
    if !hash.is_empty() {
        url.push('&');
        url.push_str(hash);
    }
    url
}

/// The flags `plans/resources.md` section 3.1 names for the app window, and nothing else
/// (footprint.md section 8.4: what each does). `--disk-cache-size` is in bytes (20 MB).
pub const MEMORY_FLAGS: [&str; 6] = [
    "--renderer-process-limit=1",
    "--disable-extensions",
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-features=Translate,MediaRouter",
    "--disk-cache-size=20000000",
];

/// Browser argv for the app window (pure, tested). `flags`: add the memory flags (`footprint.windowFlags`).
pub fn argv(bin: &str, profile: &Path, url: &str, compact: bool, flags: bool) -> Vec<String> {
    let (w, h) = if compact { COMPACT } else { FULL };
    let mut out = vec![
        bin.to_string(),
        format!("--app={url}"),
        format!("--class={}", class()),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        // Voice must start from the tray or a hotkey without a click in the page.
        "--autoplay-policy=no-user-gesture-required".into(),
        format!("--window-size={w},{h}"),
    ];
    if flags {
        out.extend(MEMORY_FLAGS.iter().map(|f| (*f).to_string()));
    }
    out
}

/// Where the window goes when its mode changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    Keep,
    At(Geom),
    /// Default spot on the active screen (KWin knows the real monitor layout).
    Default,
}

/// What a mode sets on the window (KWin script text, fixed; shared by the one-shot and the watching script).
pub(super) fn mode_body(mode: Mode) -> &'static str {
    // The main window has KWin's frame (KWin moves and resizes it); the widget is frameless (shell.md section 10).
    match mode {
        Mode::Compact => "w.noBorder = true; w.minimized = false; w.keepAbove = true; w.onAllDesktops = true; w.skipTaskbar = true; w.skipPager = true; workspace.activeWindow = w;",
        Mode::Full => "w.noBorder = false; w.minimized = false; w.keepAbove = false; w.onAllDesktops = false; w.skipTaskbar = false; w.skipPager = false; workspace.activeWindow = w;",
        Mode::Hidden => "w.skipTaskbar = true; w.minimized = true;",
    }
}

/// Where the mode puts the window (script text from the daemon's numbers only).
pub(super) fn place_code(mode: Mode, place: Place) -> String {
    match (place, mode) {
        (Place::At(g), _) => format!(" w.frameGeometry = {{x: {}, y: {}, width: {}, height: {}}};", g.x, g.y, g.w, g.h),
        (Place::Default, Mode::Compact) => format!(
            " var a = workspace.clientArea(KWin.PlacementArea, workspace.activeScreen, workspace.currentDesktop); w.frameGeometry = {{x: a.x + a.width - {w} - 24, y: a.y + a.height - {h} - 24, width: {w}, height: {h}}};",
            w = COMPACT.0,
            h = COMPACT.1
        ),
        (Place::Default, Mode::Full) => format!(
            " var a = workspace.clientArea(KWin.PlacementArea, workspace.activeScreen, workspace.currentDesktop); var fw = Math.min({w}, a.width - 80), fh = Math.min({h}, a.height - 80); w.frameGeometry = {{x: a.x + (a.width - fw) / 2, y: a.y + (a.height - fh) / 2, width: fw, height: fh}};",
            w = FULL.0,
            h = FULL.1
        ),
        _ => String::new(),
    }
}

/// KWin script that puts the app window into a mode (pure, tested).
pub fn kwin_mode_script(mode: Mode, place: Place) -> String {
    let c = serde_json::to_string(class()).unwrap_or_default();
    let (body, g) = (mode_body(mode), place_code(mode, place));
    format!("var list = workspace.windowList();\nfor (var i = 0; i < list.length; i++) {{\n  var w = list[i];\n  if (String(w.resourceClass) !== {c}) continue;\n  {body}{g}\n}}\n")
}

/// KWin script that asks the app window to close, like its close button (pure, tested).
pub fn kwin_close_script() -> String {
    let c = serde_json::to_string(class()).unwrap_or_default();
    format!("var list = workspace.windowList();\nfor (var i = 0; i < list.length; i++) {{\n  var w = list[i];\n  if (String(w.resourceClass) !== {c}) continue;\n  w.closeWindow();\n}}\n")
}

/// The Motif hint for other window managers: the system frame in full mode, none for the widget
/// (`flags, functions, decorations, input mode, status`; flag 2 says the decorations field is set).
pub fn motif_hint(mode: Mode) -> &'static str {
    if mode == Mode::Compact { "2, 0, 0, 0, 0" } else { "2, 0, 1, 0, 0" }
}

/// The frame geometry of a decorated window: the client's geometry widened by `_NET_FRAME_EXTENTS`
/// (left, right, top, bottom). KWin's `frameGeometry` takes this one, so a stored place does not creep.
pub fn frame_geom(client: Geom, extents: [u32; 4]) -> Geom {
    let [l, r, t, b] = extents;
    Geom { x: client.x - l as i32, y: client.y - t as i32, w: client.w + l + r, h: client.h + t + b }
}

/// A sane stored place for the widget (a bad drag once stored 390x124 at the screen top).
pub fn sane_compact(g: &Geom) -> bool {
    g.w >= 280 && g.h >= 320 && g.w < 700 && g.y >= 0
}

/// A sane stored place for the main window.
pub fn sane_full(g: &Geom) -> bool {
    g.w >= 560 && g.h >= 400 && g.w <= 16000 && g.h <= 9000
}

/// The mode of a window a new daemon adopts: the stored one, else from its size (a widget is narrow).
pub fn adopted_mode(stored: Option<Mode>, g: Option<Geom>) -> Mode {
    match stored {
        Some(m) if m != Mode::Hidden => m,
        _ if g.is_some_and(|g| g.w < 700) => Mode::Compact,
        _ => Mode::Full,
    }
}

/// Default compact place: bottom-right of a screen of the given size.
pub fn default_compact(screen_w: u32, screen_h: u32) -> Geom {
    Geom { x: screen_w as i32 - COMPACT.0 as i32 - 24, y: screen_h as i32 - COMPACT.1 as i32 - 64, w: COMPACT.0, h: COMPACT.1 }
}

pub fn centered_full(screen_w: u32, screen_h: u32) -> Geom {
    let (w, h) = (FULL.0.min(screen_w.saturating_sub(80)), FULL.1.min(screen_h.saturating_sub(80)));
    Geom { x: (screen_w as i32 - w as i32) / 2, y: (screen_h as i32 - h as i32) / 2, w, h }
}

/// `xwininfo -id <w>` -> geometry.
pub fn parse_xwininfo(out: &str) -> Option<Geom> {
    let num = |k: &str| out.lines().find_map(|l| l.trim().strip_prefix(k)).and_then(|v| v.trim().parse::<i64>().ok());
    Some(Geom { x: num("Absolute upper-left X:")? as i32, y: num("Absolute upper-left Y:")? as i32, w: num("Width:")? as u32, h: num("Height:")? as u32 })
}

/// Ask for the system title bar and borders in the app profile (Chromium's `browser.custom_chrome_frame`
/// false), written while the browser for this profile is not running. Returns true when the file was changed.
pub fn prefer_system_frame(profile: &Path) -> std::io::Result<bool> {
    let dir = profile.join("Default");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("Preferences");
    let mut prefs: serde_json::Value = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| serde_json::json!({}));
    if prefs["browser"]["custom_chrome_frame"] == serde_json::json!(false) {
        return Ok(false);
    }
    if !prefs["browser"].is_object() {
        prefs["browser"] = serde_json::json!({});
    }
    prefs["browser"]["custom_chrome_frame"] = serde_json::json!(false);
    std::fs::write(&path, serde_json::to_vec(&prefs)?)?;
    Ok(true)
}

/// Allow the microphone for KAgent's own origin in the app profile, so the window never
/// prompts (Chromium content setting, written while the browser for this profile is not
/// running; nothing else is granted). Returns true when the file was changed.
pub fn grant_mic(profile: &Path, origin: &str) -> std::io::Result<bool> {
    let dir = profile.join("Default");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("Preferences");
    let mut prefs: serde_json::Value = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| serde_json::json!({}));
    let key = format!("{origin},*");
    let mic = &mut prefs["profile"]["content_settings"]["exceptions"]["media_stream_mic"];
    if mic.get(&key).and_then(|v| v.get("setting")).and_then(serde_json::Value::as_i64) == Some(1) {
        return Ok(false);
    }
    if !mic.is_object() {
        *mic = serde_json::json!({});
    }
    mic[&key] = serde_json::json!({"setting": 1, "last_modified": "13440000000000000"});
    std::fs::write(&path, serde_json::to_vec(&prefs)?)?;
    Ok(true)
}
