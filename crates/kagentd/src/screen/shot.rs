//! The one capture of the screen for every look at it: `screen`, `read_text {image: {screen: true}}` and `screen find`
//! (ocr.md section 11.1). The rules are here once: a locked screen is never captured, KAgent's own approval cards are
//! never captured, and the seams of `seams.rs` stand in for the screenshot program and the lock in the tests.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kagent_core::remote::shown::{code_on_screen, ON_SCREEN};
use kagent_core::tool::ToolContext;
use kagent_core::tools::exec::exec;
use kagent_core::tools::xdg::which;

use super::{capture_argv, live};

/// Take the screenshot of `target` (`window`, `monitor` or `desktop`) into `dir`: its path, or the words that say why not.
/// `window` is part of a title to focus first (empty: the active window). `open_cards`: approval cards of this session that wait.
/// `KAGENT_FAKE_SCREENSHOT` (a PNG path) stands in for the screenshot program in the tests, which never take a picture of the owner's screen.
pub async fn capture_file(dir: &Path, target: &str, window: &str, ctx: &ToolContext, open_cards: usize) -> Result<PathBuf, String> {
    if let Some(why) = live::refusal(live::is_locked().await, open_cards) {
        return Err(why);
    }
    if code_on_screen() {
        return Err(ON_SCREEN.into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("the screenshot folder {} could not be made ({e})", dir.display()))?;
    let path = dir.join(format!("screen-{}.png", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")));
    if let Some(fake) = crate::seams::seam("KAGENT_FAKE_SCREENSHOT") {
        std::fs::copy(fake, &path).map_err(|e| e.to_string())?;
        return Ok(path);
    }
    let p = path.display().to_string();
    let Some(argv) = capture_argv(kagent_core::platform::desktop(), target, &p, |b| which(b).is_some()) else {
        return Err("no screenshot tool (spectacle or gnome-screenshot)".into());
    };
    let window = window.trim();
    if !window.is_empty() && which("xdotool").is_some() {
        let mut a = vec!["xdotool".to_string()];
        a.extend(kagent_core::tools::focus::activate_chain(window));
        let _ = exec(ctx, &a).run().await;
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    let mut r = exec(ctx, &argv).run().await.map_err(|e| e.to_string())?;
    if !path.is_file() {
        // Spectacle occasionally exits before writing; one retry.
        tokio::time::sleep(Duration::from_millis(500)).await;
        r = exec(ctx, &argv).run().await.map_err(|e| e.to_string())?;
    }
    if !path.is_file() {
        return Err(format!("screenshot failed: {}", r.render()));
    }
    Ok(path)
}
