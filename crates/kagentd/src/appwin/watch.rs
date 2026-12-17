//! A KWin script that waits for the window and keeps its border off (shell.md sections 10.8, 10.9): loaded before the browser is
//! spawned, it puts the window into its mode the moment KWin manages it, however late that is, and stays loaded for the life of the
//! window: whenever KWin gives the window its border back (the browser cleared the window's shape), the script takes it away again.
//! The daemon unloads it when the window's browser is closed.

use std::sync::Arc;
use std::time::Duration;

use super::layout::{mode_body, place_code, Place};
use super::lifecycle::Fut;
use super::{class, Mode};

/// The JavaScript test that says a window is KAgent's: the daemon's class AND the role of an app window. A normal tabbed
/// window of the same profile (a `target=_blank` link, a crash restore) has role `browser` and is never touched.
pub(super) fn mine() -> String {
    let c = serde_json::to_string(class()).unwrap_or_default();
    format!("function kagentMine(w) {{ return String(w.resourceClass) === {c} && String(w.windowRole) === \"pop-up\"; }}\n")
}

/// The window's signals after which the border is looked at. Adding a border always changes the frame or the client geometry, and
/// those signals come after KWin is done. Not `decorationChanged`: setting the border while KWin makes the decoration would call
/// KWin's decoration code from inside itself.
pub const KEEP_SIGNALS: [&str; 4] = ["activeChanged", "frameGeometryChanged", "clientGeometryChanged", "maximizedChanged"];

/// The script that waits for the window and keeps it frameless (pure, tested). Only fixed text, the class as a JSON string, and
/// numbers and enum values of the daemon go in; `hold` adds `opacity = 0` (the page's ready shows the window, `ready.rs`).
pub fn kwin_watch_script(mode: Mode, place: Place, hold: bool) -> String {
    let (body, g) = (mode_body(mode), place_code(mode, place));
    let hide = if hold { " w.opacity = 0;" } else { "" };
    let keep: String = KEEP_SIGNALS.iter().map(|s| format!("  w.{s}.connect(function () {{ kagentKeep(w); }});\n")).collect();
    format!(
        "{}function kagentKeep(w) {{ if (!w.noBorder) w.noBorder = true; }}\nfunction kagentPut(w) {{\n  if (!kagentMine(w)) return;\n  {body}{g}{hide}\n{keep}}}\nworkspace.windowAdded.connect(kagentPut);\nvar list = workspace.windowList();\nfor (var i = 0; i < list.length; i++) kagentPut(list[i]);\n",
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
}

/// Load the script, then run `spawn` (the browser). Returns what `spawn` returned and the loaded script, which the caller keeps for
/// the life of the window and unloads when it closes it. A failed spawn unloads the script at once. No KWin script (the load
/// failed): `spawn` runs alone, as before.
pub async fn watched_spawn<H: Kwin, T, F: std::future::Future<Output = Result<T, String>>>(host: Arc<H>, script: String, spawn: F) -> (Result<T, String>, Option<H::Handle>) {
    let handle = host.load(script).await;
    let spawned = spawn.await;
    match handle {
        Some(h) if spawned.is_err() => {
            host.unload(h).await;
            (spawned, None)
        }
        h => (spawned, h),
    }
}

/// How long a one-shot script stays loaded after it ran (KWin runs it inside `run`; this is only a margin before the unload).
pub const SETTLE: Duration = Duration::from_millis(300);

/// Run a one-shot script and go on at once (shell.md section 10.9): the unload waits `SETTLE` in the background, so a mode switch
/// sends the page its layout as soon as KWin has changed the window. Returns whether KWin took the script.
pub async fn run_now<H: Kwin>(host: Arc<H>, script: String) -> bool {
    let Some(handle) = host.load(script).await else { return false };
    tokio::spawn(async move {
        tokio::time::sleep(SETTLE).await;
        host.unload(handle).await;
    });
    true
}

/// The real desktop: KWin through `qdbus6`.
pub struct Live;

impl Kwin for Live {
    type Handle = kagent_core::tools::apps::LoadedScript;
    fn load(&self, script: String) -> Fut<Option<Self::Handle>> {
        Box::pin(async move {
            // A test never loads a script into the desktop it runs on.
            if cfg!(test) {
                return None;
            }
            kagent_core::tools::apps::load_kwin_script(&super::ctx(), &script).await
        })
    }
    fn unload(&self, handle: Self::Handle) -> Fut<()> {
        Box::pin(async move { kagent_core::tools::apps::unload_kwin_script(&super::ctx(), &handle).await })
    }
}

impl super::AppWindows {
    /// Keep the window's script for its life; one kept before (an earlier launch) is unloaded.
    pub(super) fn keep_script(&self, script: Option<<Live as Kwin>::Handle>) {
        let old = std::mem::replace(&mut *self.keeper.lock().unwrap(), script);
        unload_later(old);
    }

    /// The window's browser is closed: its script goes too.
    pub(super) fn drop_script(&self) {
        let old = self.keeper.lock().unwrap().take();
        unload_later(old);
    }

    /// A daemon restart found the window open: load a script that keeps its border off (KDE).
    pub(super) async fn keep_adopted(&self, mode: Mode) {
        if kagent_core::platform::desktop() != kagent_core::platform::Desktop::Kde {
            return;
        }
        let kept = Live.load(kwin_watch_script(mode, Place::Keep, false)).await;
        self.keep_script(kept);
    }
}

/// Unload a script without making the caller wait (`close` is not async).
fn unload_later(script: Option<<Live as Kwin>::Handle>) {
    let Some(script) = script else { return };
    if let Ok(rt) = tokio::runtime::Handle::try_current() {
        rt.spawn(Live.unload(script));
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
