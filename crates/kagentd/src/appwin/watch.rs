//! A KWin script that waits for the window (shell.md section 10.8, W1): loaded before the browser is spawned, it puts the
//! window into its mode the moment KWin manages it, however late that is, so a window is never seen with the system title
//! bar in compact mode. The daemon unloads it once the window is in its mode, or after 30 s.

use std::sync::Arc;
use std::time::Duration;

use super::layout::{mode_body, place_code, Place};
use super::lifecycle::Fut;
use super::{class, Mode};

/// How long the script may stay loaded when no window appears.
pub const LIMIT: Duration = Duration::from_secs(30);
/// How often the daemon looks whether the window is there.
pub const POLL: Duration = Duration::from_millis(250);
/// The script acts inside KWin's `windowAdded` call; this is only a margin before it is unloaded.
pub const SETTLE: Duration = Duration::from_millis(300);

/// The JavaScript test that says a window is KAgent's: the daemon's class AND the role of an app window. A normal tabbed
/// window of the same profile (a `target=_blank` link, a crash restore) has role `browser` and is never touched.
fn mine() -> String {
    let c = serde_json::to_string(class()).unwrap_or_default();
    format!("function kagentMine(w) {{ return String(w.resourceClass) === {c} && String(w.windowRole) === \"pop-up\"; }}\n")
}

/// The script that waits for the window (pure, tested). Only fixed text, the class as a JSON string, and numbers and enum
/// values of the daemon go in; `hold` adds `opacity = 0` (the page's ready shows the window, `ready.rs`).
pub fn kwin_watch_script(mode: Mode, place: Place, hold: bool) -> String {
    let (body, g) = (mode_body(mode), place_code(mode, place));
    let hide = if hold { " w.opacity = 0;" } else { "" };
    format!(
        "{}function kagentPut(w) {{\n  if (!kagentMine(w)) return;\n  {body}{g}{hide}\n}}\nworkspace.windowAdded.connect(kagentPut);\nvar list = workspace.windowList();\nfor (var i = 0; i < list.length; i++) kagentPut(list[i]);\n",
        mine()
    )
}

/// The script that shows or hides the app window (opacity 1 or 0; pure, tested).
pub fn kwin_opacity_script(visible: bool) -> String {
    let v = if visible { 1 } else { 0 };
    format!("{}var list = workspace.windowList();\nfor (var i = 0; i < list.length; i++) {{\n  var w = list[i];\n  if (kagentMine(w)) w.opacity = {v};\n}}\n", mine())
}

/// What the watch needs from the desktop (a fake in tests).
pub trait Kwin: Send + Sync + 'static {
    type Handle: Send + 'static;
    /// Load and run a script and leave it loaded; the handle goes back to `unload`. `None`: KWin did not take it.
    fn load(&self, script: String) -> Fut<Option<Self::Handle>>;
    fn unload(&self, handle: Self::Handle) -> Fut<()>;
    /// Whether the app window exists.
    fn window_present(&self) -> Fut<bool>;
}

/// Load the watching script, run `spawn` (the browser), and unload the script in the background once the window is there or
/// after `limit`. Returns what `spawn` returned; a failed spawn unloads the script at once. No KWin script (the load failed):
/// `spawn` runs alone, as before.
pub async fn watched_spawn<H: Kwin, T, F: std::future::Future<Output = Result<T, String>>>(host: Arc<H>, script: String, spawn: F, poll: Duration, limit: Duration) -> Result<T, String> {
    let handle = host.load(script).await;
    let spawned = spawn.await;
    if let Some(h) = handle {
        if spawned.is_err() {
            host.unload(h).await;
        } else {
            tokio::spawn(unload_when_in_place(host, h, poll, limit));
        }
    }
    spawned
}

/// Wait for the window (or the limit), give the script its margin, unload it.
async fn unload_when_in_place<H: Kwin>(host: Arc<H>, handle: H::Handle, poll: Duration, limit: Duration) {
    let mut waited = Duration::ZERO;
    while waited < limit {
        if host.window_present().await {
            tokio::time::sleep(SETTLE).await;
            break;
        }
        tokio::time::sleep(poll).await;
        waited += poll;
    }
    host.unload(handle).await;
}

/// The real desktop: KWin through `qdbus6`.
pub struct Live;

impl Kwin for Live {
    type Handle = kagent_core::tools::apps::LoadedScript;
    fn load(&self, script: String) -> Fut<Option<Self::Handle>> {
        Box::pin(async move { kagent_core::tools::apps::load_kwin_script(&super::ctx(), &script).await })
    }
    fn unload(&self, handle: Self::Handle) -> Fut<()> {
        Box::pin(async move { kagent_core::tools::apps::unload_kwin_script(&super::ctx(), &handle).await })
    }
    fn window_present(&self) -> Fut<bool> {
        Box::pin(async { super::find_window_by_class().await.is_some() })
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
