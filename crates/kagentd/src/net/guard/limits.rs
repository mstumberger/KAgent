//! Expiry, caps and the kill switch (docs/specs/network-guard.md sections 5.1, 5.2; S-05, S-06, S-07). Pure.

use super::settings::{BlockingConfig, HARD_MAX_DAYS, HARD_MAX_ENTRIES, HARD_PER_HOUR, HARD_PER_MINUTE};

/// The kill switch (S-07): the answer names where the owner switches it on and that the agent cannot.
pub const SWITCHED_OFF: &str = "blocking at the router is switched off (netguard.blocking.enabled is false). Only the owner switches it on, in Settings (settings.json or PUT /api/settings; or the switch on the Network page); the agent cannot change this setting. Nothing was sent to the router";

pub fn kill_switch(cfg: &BlockingConfig) -> Result<(), String> {
    if cfg.enabled {
        Ok(())
    } else {
        Err(SWITCHED_OFF.into())
    }
}

/// A RouterOS duration of one or more `<number><unit>` parts, units `w d h m s`: the seconds. Nothing else is accepted.
pub fn parse_duration(s: &str) -> Result<u64, String> {
    let bad = || format!("'{s}' is not a duration like 90m, 1h30m or 1d");
    if s.is_empty() || s.len() > 24 {
        return Err(bad());
    }
    let (mut total, mut num) = (0u64, String::new());
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
            continue;
        }
        let unit = match c {
            'w' => 604_800,
            'd' => 86_400,
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return Err(bad()),
        };
        let n: u64 = num.parse().map_err(|_| bad())?;
        total = total.checked_add(n.checked_mul(unit).ok_or_else(bad)?).ok_or_else(bad)?;
        num.clear();
    }
    if !num.is_empty() {
        return Err(bad());
    }
    Ok(total)
}

/// KAgent renders the router's string itself: 5400 -> `1h30m`.
pub fn render(secs: u64) -> String {
    let mut out = String::new();
    let mut left = secs;
    for (unit, name) in [(86_400, 'd'), (3600, 'h'), (60, 'm'), (1, 's')] {
        if left >= unit {
            out.push_str(&format!("{}{name}", left / unit));
            left %= unit;
        }
    }
    if out.is_empty() {
        "0s".into()
    } else {
        out
    }
}

/// The expiry in seconds (S-05): `minutes`, else the older `timeout`, else `defaultMinutes`. Empty, zero, under a minute or over
/// `maxDays` (and the hard cap) is refused: a block is never static.
pub fn expiry(minutes: Option<i64>, timeout: Option<&str>, cfg: &BlockingConfig) -> Result<u64, String> {
    let max = u64::from(cfg.max_days.min(HARD_MAX_DAYS)) * 86_400;
    let secs = match (minutes, timeout) {
        (Some(m), _) => {
            if m < 1 {
                return Err(format!("minutes must be 1 or more, got {m}"));
            }
            (m as u64).saturating_mul(60)
        }
        (None, Some(t)) => parse_duration(t.trim())?,
        (None, None) => u64::from(cfg.default_minutes) * 60,
    };
    if secs < 60 {
        return Err("the block must last at least 1 minute; a block without a timeout would be permanent".into());
    }
    if secs > max {
        return Err(format!("{} is longer than the longest block allowed ({} days, netguard.blocking.maxDays)", render(secs), max / 86_400));
    }
    Ok(secs)
}

/// What the registry counts for the caps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub active: u32,
    pub last_minute: u32,
    pub last_hour: u32,
}

/// The caps (S-06), with the numbers in the refusal.
pub fn check_caps(c: &Counts, cfg: &BlockingConfig) -> Result<(), String> {
    check_caps_n(c, cfg, 1)
}

/// The caps for `n` new entries at once (a lockdown writes two): every one of them must fit, before the first is written.
pub fn check_caps_n(c: &Counts, cfg: &BlockingConfig, n: u32) -> Result<(), String> {
    let needs = if n > 1 { format!(", and this writes {n} entries") } else { String::new() };
    let entries = cfg.max_entries.min(HARD_MAX_ENTRIES);
    if c.active + n > entries {
        return Err(format!("{} KAgent block entries are active, the cap is {entries} (netguard.blocking.maxEntries){needs}", c.active));
    }
    let minute = cfg.per_minute.min(HARD_PER_MINUTE);
    if c.last_minute + n > minute {
        return Err(format!("{} blocks in the last minute, the cap is {minute} (netguard.blocking.perMinute){needs}", c.last_minute));
    }
    let hour = cfg.per_hour.min(HARD_PER_HOUR);
    if c.last_hour + n > hour {
        return Err(format!("{} blocks in the last hour, the cap is {hour} (netguard.blocking.perHour){needs}", c.last_hour));
    }
    Ok(())
}

/// The comment the router gets (G9): `kagent: <reason>`, the reason reduced to letters, digits, spaces and `. , : _ / -`, at most
/// 60 characters. The model's text never reaches the router as it is.
pub fn comment(reason: &str) -> String {
    let kept: String = reason.chars().map(|c| if c.is_ascii_alphanumeric() || " .,:_/-".contains(c) { c } else { ' ' }).collect();
    let words = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = words.chars().take(60).collect();
    let cut = cut.trim();
    format!("kagent: {}", if cut.is_empty() { "blocked by the owner" } else { cut })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on() -> BlockingConfig {
        BlockingConfig { enabled: true, ..Default::default() }
    }

    #[test]
    fn timeouts_are_parsed_strictly_and_rendered_by_kagent() {
        let c = on();
        assert_eq!(expiry(None, Some("90m"), &c).map(render), Ok("1h30m".into()));
        assert_eq!(expiry(None, Some("1d"), &c).map(render), Ok("1d".into()));
        assert_eq!(expiry(None, Some("3600s"), &c).map(render), Ok("1h".into()));
        assert_eq!(expiry(Some(90), None, &c).map(render), Ok("1h30m".into()));
        assert_eq!(expiry(None, None, &c).map(render), Ok("1h".into()));
        for bad in ["", "0s", "0", "40d", "30s", "1x", "1h 30m", "-5m", "1h30", "8d", "99999999999999999999w"] {
            assert!(expiry(None, Some(bad), &c).is_err(), "{bad} must be refused");
        }
        assert!(expiry(Some(0), None, &c).is_err());
        assert!(expiry(Some(-1), None, &c).is_err());
        assert!(expiry(Some(7 * 1440 + 1), None, &c).is_err());
        let thirty = BlockingConfig { max_days: 30, ..on() };
        assert!(expiry(None, Some("30d"), &thirty).is_ok());
        assert!(expiry(None, Some("31d"), &BlockingConfig { max_days: 99, ..on() }).is_err(), "the hard cap holds over a wrong setting");
    }

    #[test]
    fn the_sixth_block_in_a_minute_and_the_201st_entry_are_refused() {
        let c = on();
        assert!(check_caps(&Counts { active: 4, last_minute: 4, last_hour: 4 }, &c).is_ok());
        assert!(check_caps(&Counts { active: 5, last_minute: 5, last_hour: 5 }, &c).unwrap_err().contains("5 blocks in the last minute, the cap is 5"));
        assert!(check_caps(&Counts { active: 200, last_minute: 0, last_hour: 0 }, &c).unwrap_err().contains("the cap is 200"));
        assert!(check_caps(&Counts { active: 0, last_minute: 0, last_hour: 30 }, &c).unwrap_err().contains("last hour"));
        // Two entries at once: both must fit.
        assert!(check_caps_n(&Counts { active: 198, last_minute: 3, last_hour: 28 }, &c, 2).is_ok());
        assert!(check_caps_n(&Counts { active: 199, last_minute: 0, last_hour: 0 }, &c, 2).unwrap_err().contains("this writes 2 entries"));
        assert!(check_caps_n(&Counts { active: 0, last_minute: 4, last_hour: 0 }, &c, 2).unwrap_err().contains("last minute"));
    }

    #[test]
    fn the_kill_switch_and_the_comment() {
        let off = kill_switch(&BlockingConfig::default()).unwrap_err();
        assert!(off.contains("netguard.blocking.enabled") && off.contains("Only the owner switches it on") && off.contains("the agent cannot"), "{off}");
        assert!(kill_switch(&on()).is_ok());
        assert_eq!(comment("mining pool\n/ip firewall filter remove [find]; \u{202e}x"), "kagent: mining pool /ip firewall filter remove find x");
        assert_eq!(comment(""), "kagent: blocked by the owner");
        assert_eq!(comment(&"a".repeat(100)).len(), "kagent: ".len() + 60);
    }
}
