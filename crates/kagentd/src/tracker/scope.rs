//! What may be stored of a window (time-tracker.md section 4).

/// A title as it is stored: through the redaction, then cut to `max` characters (the redaction first, so a secret is never cut in
/// half and left readable). Control characters go.
pub fn clean_title(title: &str, max: usize, redact: &dyn Fn(&str) -> String) -> String {
    let redacted = redact(title);
    let plain: String = redacted.chars().filter(|c| !c.is_control()).collect();
    let plain = plain.trim();
    if plain.chars().count() <= max {
        return plain.to_string();
    }
    let cut: String = plain.chars().take(max.saturating_sub(1)).collect();
    format!("{}\u{2026}", cut.trim_end())
}
