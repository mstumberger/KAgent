//! `screen find {text}` (ocr.md section 11.3): the boxes of a label on the screen, in SCREEN coordinates, for the click tool. The
//! capture and its rules are `shot.rs`'s; the reading is the OCR engines'. This file turns a page into boxes and knows where a capture
//! starts on the desktop. It never clicks.

use std::time::Duration;

use kagent_core::tool::ToolContext;
use kagent_core::tools::exec::exec;
use serde::Serialize;
use serde_json::json;

use crate::ocr::screen::UNTRUSTED_SCREEN;
use crate::ocr::Page;

/// At most this many boxes are returned.
pub const MAX_BOXES: usize = 5;

/// One box: the text of the line (or of the part of it that matched) and where it is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Found {
    pub text: String,
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    pub confidence: f64,
}

fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The lines of `page` that hold `text` (case-insensitive), best first: a line that is exactly the text, then a whole word, then the shorter
/// line, then the more confident one. The box of a part of a line is estimated from the share of its characters; `size` is the picture in pixels (the
/// engine's units are scaled to it) and `origin` where the picture starts on the desktop.
pub fn boxes(page: &Page, size: (u32, u32), origin: (i32, i32), text: &str) -> Vec<Found> {
    let needle = squeeze(text).to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let scale = |picture: u32, page_units: f64| if picture > 0 && page_units > 0.0 { f64::from(picture) / page_units } else { 1.0 };
    let (sx, sy) = (scale(size.0, page.width), scale(size.1, page.height));
    let mut found: Vec<(bool, bool, usize, Found)> = Vec::new();
    for line in &page.lines {
        let hay = squeeze(&line.text).to_lowercase();
        let Some(at) = hay.find(&needle) else { continue };
        let total = hay.chars().count().max(1) as f64;
        let start = hay[..at].chars().count() as f64;
        let len = needle.chars().count() as f64;
        let exact = hay == needle;
        // A whole word ("Save" in "Save as...") is a better label than the end of another one ("Unsaved").
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        let word = edge(hay[..at].chars().last()) && edge(hay[at + needle.len()..].chars().next());
        let [bx, by, bw, bh] = line.bbox;
        let (px, pw) = if exact { (bx, bw) } else { (bx + bw * start / total, bw * len / total) };
        let shown = if exact { squeeze(&line.text) } else { squeeze(&line.text).chars().skip(start as usize).take(len as usize).collect() };
        found.push((
            exact,
            word,
            hay.chars().count(),
            Found {
                text: shown,
                x: (px * sx).round() as i64 + i64::from(origin.0),
                y: (by * sy).round() as i64 + i64::from(origin.1),
                width: ((pw * sx).round() as i64).max(1),
                height: ((bh * sy).round() as i64).max(1),
                confidence: (line.confidence * 1000.0).round() / 1000.0,
            },
        ));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)).then(b.3.confidence.total_cmp(&a.3.confidence)));
    found.into_iter().take(MAX_BOXES).map(|(_, _, _, f)| f).collect()
}

/// The answer of the tool: fenced, the boxes as JSON, and the reminder that nothing was clicked.
pub fn render(text: &str, target: &str, found: &[Found]) -> String {
    let what = if target == "window" { "the active window" } else { target };
    if found.is_empty() {
        return format!("{UNTRUSTED_SCREEN}\nno text containing \"{text}\" was found on {what}. It may be hidden, too small or written differently: try `read_text` on the screen to see what is read.");
    }
    let body = serde_json::to_string_pretty(&json!(found)).unwrap_or_default();
    format!("{UNTRUSTED_SCREEN}\n{} for \"{text}\" on {what}, best first, in screen coordinates (pixels from the top left of the desktop). The centre of a box is (x + width / 2, y + height / 2). This call did not click: pass a centre to the click tool, which asks as every click does.\n{body}", if found.len() == 1 { "1 box".to_string() } else { format!("{} boxes", found.len()) })
}

/// `X=412\nY=300` of `xdotool getwindowgeometry --shell`.
pub fn parse_geometry(shell: &str) -> Option<(i32, i32)> {
    let get = |key: &str| shell.lines().find_map(|l| l.strip_prefix(key).and_then(|v| v.trim().parse::<i32>().ok()));
    Some((get("X=")?, get("Y=")?))
}

/// `_NET_FRAME_EXTENTS(CARDINAL) = 1, 1, 30, 1` (left, right, top, bottom) of `xprop`: the left and top of the frame the screenshot includes.
pub fn parse_extents(xprop: &str) -> (i32, i32) {
    let nums: Vec<i32> = xprop.split('=').nth(1).map(|v| v.split(',').filter_map(|n| n.trim().parse().ok()).collect()).unwrap_or_default();
    match nums.as_slice() {
        [left, _, top, _] => (*left, *top),
        _ => (0, 0),
    }
}

/// `1920 1080` of `xdotool getdisplaygeometry`, or `1920x1080` of the test seam.
pub fn parse_size(s: &str) -> Option<(u32, u32)> {
    let mut n = s.split(|c: char| c == 'x' || c.is_whitespace()).filter(|p| !p.is_empty()).map(|p| p.parse::<u32>());
    match (n.next(), n.next(), n.next()) {
        (Some(Ok(w)), Some(Ok(h)), None) => Some((w, h)),
        _ => None,
    }
}

const UNKNOWN_WINDOW: &str = "the window's position is not known (it is found through xdotool on X11): use target \"desktop\", whose boxes start at 0,0.";
const UNKNOWN_MONITOR: &str = "the position of this monitor is not known (the picture is not the whole desktop): use target \"desktop\", whose boxes start at 0,0.";

/// Where a capture of `target` starts on the desktop, or why that is not known (then no box is given: a wrong one clicks the wrong place).
/// `size` is the captured picture. Seams (debug builds): `KAGENT_FAKE_WINDOW_AT=x,y`, `KAGENT_FAKE_DESKTOP=WxH`.
pub async fn origin(target: &str, size: (u32, u32), ctx: &ToolContext) -> Result<(i32, i32), String> {
    match target {
        "desktop" => Ok((0, 0)),
        "monitor" => {
            let desktop = match crate::seams::seam("KAGENT_FAKE_DESKTOP") {
                Some(fake) => parse_size(&fake),
                None => run(ctx, &["xdotool", "getdisplaygeometry"]).await.and_then(|o| parse_size(&o)),
            };
            if desktop == Some(size) { Ok((0, 0)) } else { Err(UNKNOWN_MONITOR.into()) }
        }
        _ => {
            if let Some(fake) = crate::seams::seam("KAGENT_FAKE_WINDOW_AT") {
                return fake.split_once(',').and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?))).ok_or_else(|| UNKNOWN_WINDOW.to_string());
            }
            let id = run(ctx, &["xdotool", "getactivewindow"]).await.map(|o| o.trim().to_string()).filter(|id| !id.is_empty()).ok_or(UNKNOWN_WINDOW)?;
            let (x, y) = run(ctx, &["xdotool", "getwindowgeometry", "--shell", &id]).await.and_then(|o| parse_geometry(&o)).ok_or(UNKNOWN_WINDOW)?;
            let (left, top) = run(ctx, &["xprop", "-id", &id, "_NET_FRAME_EXTENTS"]).await.map(|o| parse_extents(&o)).unwrap_or((0, 0));
            Ok((x - left, y - top))
        }
    }
}

async fn run(ctx: &ToolContext, argv: &[&str]) -> Option<String> {
    if kagent_core::tools::xdg::which(argv[0]).is_none() {
        return None;
    }
    let mut c = ToolContext::standalone(Duration::from_secs(5), 64_000);
    c.cancel = ctx.cancel.clone();
    exec(&c, argv).run().await.ok().filter(|r| r.success()).map(|r| r.stdout)
}

#[cfg(test)]
mod tests;
