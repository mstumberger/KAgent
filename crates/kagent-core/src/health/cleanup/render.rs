//! What the agent reads when it lists a group (docs/specs/health.md section 7.4): fenced, control characters replaced, cut.

use super::guard::{clean_text, FENCE};
use super::model::*;
use crate::health::parse::human;

fn when(t: Option<i64>, now: i64) -> String {
    t.map(|t| format!("{} days ago", ((now - t) / 86_400).max(0))).unwrap_or_else(|| "unknown".into())
}

/// One line per group, for the call without an id.
pub fn render_groups(lists: &[(Group, Option<GroupList>)]) -> String {
    let mut out = String::from("Cleanup groups of the Disk page (list one with health cleanup and its id; removal is the owner's, on the Disk page):\n");
    for (g, l) in lists {
        let held = match l {
            None => "not listed yet".to_string(),
            Some(l) if l.unavailable.is_some() => l.unavailable.clone().unwrap_or_default(),
            Some(l) => format!("{} items, {} (listed earlier)", l.shown, human(l.total_bytes)),
        };
        out.push_str(&format!("- {}: {} - {held}\n", g.id(), g.name()));
    }
    out
}

pub fn render_list(group: Group, l: &GroupList) -> String {
    let mut out = format!("{FENCE}\n{} ({}):\n", group.name(), group.id());
    if let Some(why) = &l.unavailable {
        out.push_str(&format!("{why}\n"));
        for c in &l.owner_commands {
            out.push_str(&format!("  for the owner to run: {}\n", clean_text(&c.text, 120)));
        }
        return out;
    }
    if l.items.is_empty() {
        out.push_str("Nothing found.\n");
    }
    for i in &l.items {
        out.push_str(&format!("- {} [{}] {} (last used {}; {}){}\n", clean_text(&i.title, 120), i.id.split(':').next().unwrap_or(""), human(i.bytes), when(i.last_used, l.listed_at), match i.state {
            State::Safe => "safe",
            State::Warn => "warning",
            State::InUse => "in use",
            State::ListOnly => "list only",
        }, i.warning.as_ref().map(|w| format!(": {}", clean_text(w, 160))).unwrap_or_default()));
    }
    out.push_str(&format!("Total {} in {} items{}.\n", human(l.total_bytes), l.shown, l.note.as_ref().map(|n| format!("; {}", clean_text(n, 200))).unwrap_or_default()));
    if l.partial {
        out.push_str(&format!("Partial: {}.\n", l.partial_reason.clone().unwrap_or_default()));
    }
    out.push_str("Removal is the owner's, on the Disk page. Nothing was removed.\n");
    out
}
