//! An export as Markdown and as CSV (security-checks.md section 20.4, rule E5): no word of a finding can run in a spreadsheet, or make a
//! link, an image, HTML or a heading.

use super::export::{Bundle, Entry};
use super::md::{block, code};

fn date(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0).unwrap_or_default().format("%Y-%m-%d %H:%M UTC").to_string()
}

fn finding(n: usize, f: &Entry, out: &mut Vec<String>) {
    out.push(format!("### Finding {n}"));
    out.push(String::new());
    for (name, value) in [("Title", &f.title), ("Id", &f.id), ("Check", &f.check), ("Severity", &f.severity), ("State", &f.state), ("Where", &f.place), ("How sure", &f.caveat), ("What to do", &f.fix)] {
        out.push(format!("- {name}: {}", code(value)));
    }
    if let Some(claim) = &f.claim {
        out.push(format!("- Written by a model, not checked: {}", code(claim)));
    }
    if let (Some(reason), Some(until)) = (&f.accepted_reason, f.accepted_until) {
        out.push(format!("- Accepted until {}: {}", date(until), code(reason)));
    }
    out.push(format!("- First seen: {}, last seen: {}", date(f.first_seen), date(f.last_seen)));
    if let Some(ticket) = &f.ticket {
        out.push(format!("- Ticket: {}", code(ticket)));
    }
    out.push(format!("- Retests: {}", f.retests_total));
    for r in &f.retests {
        out.push(format!("  - {}: {} - {} (KAgent {}, check version {}, run {})", date(r.at), code(&r.result), code(&r.reason), code(&r.tool_version), r.check_version, code(&r.run)));
    }
    // A plain line between the list and a block: after a list item an indented line would be text of that item.
    for piece in &f.evidence {
        out.extend([String::new(), format!("Evidence, {}:", code(&piece.role)), String::new(), block(&piece.text)]);
    }
    out.push(String::new());
}

pub fn markdown(b: &Bundle, one: bool) -> String {
    let mut out = vec![
        format!("# KAgent security checks: {}", if one { "one finding" } else { "report" }),
        String::new(),
        format!("Made: {}, KAgent {}", date(b.made_at), b.tool_version),
        String::new(),
        format!("- Target: {}", code(&b.target.label)),
        format!("- Kind: {}", code(b.target.kind)),
        format!("- Value: {}", code(&b.target.value)),
        String::new(),
    ];
    if !one {
        out.extend(["## Last run".to_string(), String::new()]);
        match &b.run {
            None => out.push("Never run.".into()),
            Some(run) => {
                for c in &run.checks {
                    let why = c.why.as_deref().map(|w| format!(", why: {}", code(w))).unwrap_or_default();
                    let note = c.note.as_deref().map(|n| format!(", note: {}", code(n))).unwrap_or_default();
                    out.push(format!("- {} {}: {}{why}{note}", date(run.at), code(&c.check), code(&c.outcome)));
                }
            }
        }
        out.push(String::new());
    }
    out.extend(["## Findings".to_string(), String::new()]);
    if b.findings.is_empty() {
        out.extend(["No findings in this export.".to_string(), String::new()]);
    }
    for (n, f) in b.findings.iter().enumerate() {
        finding(n + 1, f, &mut out);
    }
    if !b.assets.is_empty() || b.other_assets > 0 {
        out.extend(["## Assets".to_string(), String::new()]);
        out.extend(b.assets.iter().map(|a| format!("- {}: {}", code(&a.kind), code(&a.value))));
        if b.other_assets > 0 {
            out.extend([String::new(), format!("{} addresses or hosts that are not targets were seen.", b.other_assets)]);
        }
        out.push(String::new());
    }
    out.extend(["## Not checked".to_string(), String::new()]);
    out.extend(b.not_checked.iter().map(|l| format!("- {}", code(l))));
    out.extend([String::new(), b.notice.to_string(), String::new()]);
    out.join("\n")
}

/// Where a program that takes another separator, or breaks a line inside a cell, would start a cell of its own.
const BREAKS: [char; 4] = [';', '\t', '\r', '\n'];

/// Whether `rest`, as the start of a cell, can be read as a formula: its first character after spaces and quote marks is one of the
/// signs, also in their full-width forms.
fn formula(rest: &str) -> bool {
    let first = rest.trim_start_matches(|c: char| c == '"' || (c.is_whitespace() && !BREAKS.contains(&c)));
    first.starts_with(['=', '+', '-', '@', '\u{ff1d}', '\u{ff0b}', '\u{ff0d}', '\u{ff20}'])
}

/// One cell: quoted, quotes doubled, line breaks kept inside. A `'` stands where a spreadsheet would read a formula: at the start, and
/// after every `;`, tab or line break inside, which another separator setting takes for the start of a cell.
pub fn cell(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 3);
    if text.starts_with(['\t', '\r', '\n']) || formula(text) {
        out.push('\'');
    }
    for (at, c) in text.char_indices() {
        out.push(c);
        if BREAKS.contains(&c) && formula(&text[at + c.len_utf8()..]) {
            out.push('\'');
        }
    }
    format!("\"{}\"", out.replace('"', "\"\""))
}

pub const COLUMNS: [&str; 17] = ["id", "target", "check", "severity", "title", "where", "caveat", "fix", "state", "acceptedReason", "acceptedUntil", "firstSeen", "lastSeen", "ticket", "retests", "lastRetest", "modelClaim"];

pub fn csv(b: &Bundle) -> String {
    // The last column carries the sentence in its head, so a file with no finding carries it too.
    let head: Vec<String> = COLUMNS.iter().map(|c| cell(c)).chain([cell(&format!("notice: {}", b.notice))]).collect();
    let mut out = head.join(",") + "\r\n";
    for f in &b.findings {
        let last = f.retests.first().map(|r| format!("{} {}", r.result, date(r.at))).unwrap_or_default();
        let until = f.accepted_until.map(date).unwrap_or_default();
        let values = [
            &f.id, &b.target.label, &f.check, &f.severity, &f.title, &f.place, &f.caveat, &f.fix, &f.state,
            f.accepted_reason.as_ref().unwrap_or(&String::new()), &until, &date(f.first_seen), &date(f.last_seen),
            f.ticket.as_ref().unwrap_or(&String::new()), &f.retests_total.to_string(), &last, f.claim.as_ref().unwrap_or(&String::new()),
        ]
        .map(|v| cell(v));
        out.push_str(&values.join(","));
        out.push_str(",\"\"\r\n");
    }
    out
}
