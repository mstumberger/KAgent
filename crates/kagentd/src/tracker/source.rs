//! What the sampler reads of the desktop (time-tracker.md section 2): the lock, the idle time and the focused window. The real one
//! goes through `kagent_core::platform::active`; the tests script a fake one, and never look at the owner's desktop.

use std::time::Duration;

use async_trait::async_trait;
use kagent_core::platform::active::{self, Focused};
use kagent_core::tool::ToolContext;

#[async_trait]
pub trait Source: Send + Sync {
    /// The session is locked (logind's `LockedHint`).
    async fn locked(&self) -> bool;
    /// Seconds since the last input, or why it cannot be read.
    async fn idle_secs(&self) -> Result<u64, String>;
    /// The focused window; `Ok(None)` when none has the focus; `Err` with the reason when this session cannot say.
    async fn window(&self) -> Result<Option<Focused>, String>;
}

/// The owner's desktop.
pub struct Desktop;

fn ctx() -> ToolContext {
    ToolContext::standalone(Duration::from_secs(5), 200_000)
}

#[async_trait]
impl Source for Desktop {
    async fn locked(&self) -> bool {
        crate::screen::live::is_locked().await
    }

    async fn idle_secs(&self) -> Result<u64, String> {
        active::idle_seconds(&ctx()).await
    }

    async fn window(&self) -> Result<Option<Focused>, String> {
        // An X11 session: one kept connection, no program. Anything else, or a failed read, goes the old way.
        if active::reader() == active::Reader::X11 {
            if let Some(w) = super::x11::focused_window() {
                return Ok(w);
            }
        }
        active::focused_window(&ctx()).await
    }
}
