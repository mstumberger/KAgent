//! The report as text for the model and the owner's chat (docs/specs/health.md section 1).

use super::model::*;
use super::parse::human;

pub fn render_cause(c: &Cause) -> String {
    let mut out = format!("[{}] {} ({}, {}, confidence {:?})\n{}\n", c.id, c.title, if c.bytes > 0 { human(c.bytes) } else { "no size".into() }, format_args!("{} found", c.count), c.confidence, c.summary);
    for e in &c.evidence {
        out.push_str(&format!("  evidence: `{}`{} - {}\n", e.command, e.count.map(|n| format!(" -> {n}")).unwrap_or_default(), e.note));
    }
    for i in &c.items {
        out.push_str(&format!("  - {i}\n"));
    }
    for a in &c.actions {
        match a {
            Action::NoRoot { what, reversible } => out.push_str(&format!("  action, no root ({}): {what} Ask for `health fix {}` and the owner approves it.\n", if *reversible { "reversible" } else { "NOT reversible" }, c.id)),
            Action::OwnerCommand { commands } => {
                out.push_str("  action, the owner runs (KAgent never runs these):\n");
                for k in commands {
                    out.push_str(&format!("    {}   # {}{}\n", k.text, k.why, if k.root { " (needs root)" } else { "" }));
                }
            }
            Action::NotFixable { reason } => out.push_str(&format!("  not fixable here: {reason}\n")),
        }
    }
    out
}

pub fn render_report(r: &Report) -> String {
    let mut out = format!("Health scan {} ({:.1} s): {} causes\n", r.scanned_at, r.took_ms as f64 / 1000.0, r.causes.len());
    if r.causes.is_empty() {
        out.push_str("Nothing to fix: no cause crossed its threshold in the areas that could be read.\n");
    }
    for (i, c) in r.causes.iter().enumerate() {
        out.push_str(&format!("\n{}. {}", i + 1, render_cause(c)));
    }
    if !r.unavailable.is_empty() {
        out.push_str("\n## not available here\n");
        for u in &r.unavailable {
            out.push_str(&format!("- {}: {} (`{}`)\n", u.area, u.reason, u.command));
        }
    }
    out
}
