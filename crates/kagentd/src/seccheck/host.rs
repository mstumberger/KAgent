//! Host names and ssh aliases as targets (security-checks.md sections 5.2 and 5.3, T-17): one normal form, compared exactly.

use std::net::IpAddr;

use reqwest::Url;

use crate::web::guard::check_host;

/// A host name only, normalised: lower case, no trailing dot, punycode. A scheme, port, path, user or address literal (also a decimal or
/// hex form), a name of one label and a local name are refused.
pub fn site(raw: &str) -> Result<String, String> {
    let not = |why: &str| Err(format!("give a host name only, like example.org: {why}"));
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 253 {
        return not("it is empty or too long");
    }
    if raw.chars().any(|c| c.is_whitespace() || c.is_control() || "/:@?#[]\\%".contains(c) || kagent_core::safety::hidden_char(c)) {
        return not("no scheme, port, path, user, space or address is allowed");
    }
    let name = raw.strip_suffix('.').unwrap_or(raw);
    // The parser of the client: it maps to lower case and punycode, and reads `127.1` or `0x7f.0.0.1` as the address it is.
    let Some(host) = Url::parse(&format!("https://{name}/")).ok().and_then(|u| u.host_str().map(str::to_string)) else {
        return not("it is not a host name");
    };
    if host.starts_with('[') || host.parse::<IpAddr>().is_ok() {
        return not("an address is not a host name");
    }
    // As stored (punycode) it can be longer than as typed.
    if host.len() > 253 {
        return not("it is too long");
    }
    let label_ok = |l: &str| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if !host.contains('.') || !host.split('.').all(label_ok) {
        return not("it has one label, or a character no host name has");
    }
    if check_host(&host).is_err() {
        return not("it is a name of a local network");
    }
    Ok(host)
}

/// An alias of the owner's ssh config: 1 to 64 of `A-Z a-z 0-9 . _ -`, never read as a flag.
pub fn alias(raw: &str) -> Result<String, String> {
    let ok = !raw.is_empty() && raw.len() <= 64 && !raw.starts_with('-') && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if ok {
        Ok(raw.to_string())
    } else {
        Err("an ssh alias is 1 to 64 of A-Z a-z 0-9 . _ - and does not start with -".into())
    }
}
