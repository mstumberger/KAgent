//! The xdotool way of `terminal send` (Konsole without its D-Bus typing): the Konsole window of the session's process is found, checked,
//! activated by its id, and typed into; the active window is checked again before the text and before Enter, so nothing goes into KAgent's
//! own window (time-tracker.md section 13.7.1).

use crate::platform::own_window::{self, Desk, Landing, Session};
use crate::tool::{ToolContext, ToolOutput};

/// `None`: this way is not available (Wayland, no xdotool, no window of that process); the caller says what the owner can do.
pub async fn type_into_konsole(desk: &dyn Desk, ctx: &ToolContext, pid: &str, text: &str, enter: bool, cwd: &str) -> anyhow::Result<Option<ToolOutput>> {
    if desk.session() == Session::Wayland || !desk.has("xdotool") || pid.is_empty() || !pid.chars().all(|c| c.is_ascii_digit()) {
        return Ok(None);
    }
    let Ok(Some(win)) = desk.search(ctx, &["--pid".into(), pid.into()], true).await else { return Ok(None) };
    if let Some(why) = own_window::check(desk, ctx, Landing::Window(win.clone())).await {
        return Ok(Some(ToolOutput::error(why)));
    }
    let mut steps = vec![vec!["xdotool".to_string(), "windowactivate".into(), "--sync".into(), win]];
    if !text.is_empty() {
        steps.push(vec!["xdotool".into(), "type".into(), "--delay".into(), "8".into(), "--".into(), text.to_string()]);
    }
    if enter {
        // Separate command: `type` would type "key Return" as text.
        steps.push(super::focus::enter_cmd());
    }
    for (i, cmd) in steps.iter().enumerate() {
        if i > 0 {
            if let Some(why) = own_window::check(desk, ctx, Landing::Active).await {
                return Ok(Some(ToolOutput::error(why)));
            }
        }
        let r = desk.run(ctx, cmd).await?;
        if !r.success() {
            return Ok(Some(ToolOutput::error(r.render())));
        }
    }
    Ok(Some(ToolOutput::ok(format!("typed into the Konsole window of {cwd} (its current tab) with xdotool{}", if enter { " and pressed Enter" } else { "" }))))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::platform::own_window::fake::{FakeDesk, OTHER, OWN};
    use crate::platform::own_window::REFUSED;

    fn ctx() -> ToolContext {
        ToolContext::standalone(Duration::from_secs(5), 16_000)
    }

    #[tokio::test]
    async fn the_xdotool_way_never_types_into_kagents_window() {
        // The process's window is KAgent's: nothing runs.
        let d = Arc::new(FakeDesk::x11().find(&["--pid", "4242"], &[OWN]));
        let out = type_into_konsole(d.as_ref(), &ctx(), "4242", "ls", true, "/tmp").await.unwrap().unwrap();
        assert!(out.is_error && out.content.contains(REFUSED), "{}", out.content);
        assert!(d.ran().is_empty());
        // The Konsole was activated but KAgent's window stayed active: no text, no Enter.
        let mut d = FakeDesk::x11().find(&["--pid", "4242"], &[OTHER]);
        d.active = Some(OWN.into());
        let d = Arc::new(d);
        let out = type_into_konsole(d.as_ref(), &ctx(), "4242", "ls", true, "/tmp").await.unwrap().unwrap();
        assert!(out.is_error && out.content.contains(REFUSED), "{}", out.content);
        assert!(d.inputs().is_empty(), "{:?}", d.ran());
        // The Konsole: activated by its id, typed, Enter.
        let d = Arc::new(FakeDesk::x11().find(&["--pid", "4242"], &[OTHER]));
        let out = type_into_konsole(d.as_ref(), &ctx(), "4242", "ls", true, "/tmp").await.unwrap().unwrap();
        assert!(!out.is_error, "{}", out.content);
        assert_eq!(d.ran().len(), 3);
    }
}
