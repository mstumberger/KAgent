//! What `ui show` sends and answers (ui-settings.md section 3): the view, the session or the settings section to open.

use serde_json::{json, Value};

use super::{SECTIONS, VIEWS};

/// The `show` command: its args and what to answer the caller. The former tabs
/// `providers` and `tools` open the settings sections `models` and `tools`. A section
/// is kept only for `settings` and only when `SECTIONS` has it: an unknown one is
/// dropped (the UI opens the page used last) and the answer says so.
pub(super) fn show_command(view: &str, session: &str, section: &str) -> Result<(Value, String), String> {
    if view.is_empty() && session.is_empty() {
        return Err("give view or session".into());
    }
    let (view, former) = match view {
        "providers" => ("settings", "models"),
        "tools" => ("settings", "tools"),
        // No view: only a session is opened.
        v if v.is_empty() || VIEWS.contains(&v) => (v, ""),
        _ => return Err(format!("unknown view {view}; one of {}", VIEWS.join(", "))),
    };
    let mut args = json!({"view": view, "session": session});
    let mut note = String::new();
    if view == "settings" {
        let keep = if SECTIONS.contains(&section) { section } else { former };
        if !keep.is_empty() {
            args["section"] = json!(keep);
        }
        if !section.is_empty() && !SECTIONS.contains(&section) {
            note = format!(" (unknown section {section}, dropped; one of {})", SECTIONS.join(", "));
        }
    }
    Ok((args, format!("show {view}{session}{note}")))
}

/// What `ui show` answers: the page that was opened ("show settings" -> "the settings page was opened in the UI").
pub(super) fn shown_page(what: &str) -> String {
    let page = what.strip_prefix("show ").unwrap_or(what);
    let (page, note) = page.split_once(" (").map_or((page, String::new()), |(p, n)| (p, format!(" ({n}")));
    format!("the {page} page was opened in the UI{note}")
}
