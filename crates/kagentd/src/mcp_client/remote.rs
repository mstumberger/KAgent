//! The rules of an entry that is an address (mcp-client.md section 8.1): the URL, the header names and the values. Pure functions; the
//! classification of an address is `web/guard.rs`, not a second copy.

use reqwest::Url;

use crate::web::guard::{self, Refusal};

/// Headers the transport sets itself: an entry may not name them.
pub const FORBIDDEN_HEADERS: [&str; 9] = ["host", "content-length", "content-type", "accept", "mcp-session-id", "mcp-protocol-version", "connection", "transfer-encoding", "cookie"];

/// A query parameter whose name contains one of these is taken for a secret (a URL is shown and logged).
pub const SECRET_WORDS: [&str; 9] = ["key", "token", "secret", "pass", "auth", "sig", "cred", "bearer", "jwt"];

pub const MAX_HEADERS: usize = 16;

/// A loopback host: `127.0.0.0/8`, `::1`, `localhost` and `*.localhost`.
pub fn is_loopback_host(host: &str) -> bool {
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(a) => a.is_loopback(),
            std::net::IpAddr::V6(a) => a.is_loopback() || a.to_ipv4_mapped().is_some_and(|v| v.is_loopback()),
        };
    }
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    name == "localhost" || name.ends_with(".localhost")
}

/// Whether the host is one that needs the owner's tick: an address or a name of this machine or a local network.
pub fn is_local_host(host: &str) -> bool {
    guard::check_host(host).is_err()
}

/// The URL of an entry. `local` is the owner's "this server is on my network".
pub fn check_url(raw: &str, local: bool) -> Result<Url, String> {
    let url = guard::check_shape(raw).map_err(|r| match r {
        Refusal::UserInfo => "the address has a user:password@ part: put the token in a header".to_string(),
        Refusal::NoHost => "the address has no host".to_string(),
        _ => "the address is an https:// URL (http:// only for localhost)".to_string(),
    })?;
    if url.fragment().is_some() {
        return Err("the address has a # part, which is never sent: take it out".into());
    }
    let host = guard::host_of(&url).ok_or("the address has no host")?;
    if url.scheme() == "http" && !is_loopback_host(&host) {
        return Err("http is only for localhost or a loopback address: use https://".into());
    }
    if !local && is_local_host(&host) {
        return Err(format!("{host} is on this machine or a local network: tick \"this server is on my network\" to allow it"));
    }
    for (name, _) in url.query_pairs() {
        let lower = name.to_ascii_lowercase();
        if SECRET_WORDS.iter().any(|w| lower.contains(w)) {
            return Err(format!("the query parameter '{}' looks like a secret, and an address is shown and logged: put it in a header", name.chars().take(40).collect::<String>()));
        }
    }
    Ok(url)
}

/// A header name: an RFC 7230 token, and not one the transport sets.
pub fn valid_header_name(name: &str) -> Result<(), String> {
    let token = !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
    if !token {
        return Err(format!("'{}' is not a header name (letters, digits and - _ . only)", name.chars().take(40).collect::<String>()));
    }
    if FORBIDDEN_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
        return Err(format!("the header {name} is set by KAgent itself and cannot be given"));
    }
    Ok(())
}

/// A value: visible ASCII and spaces, one line, not empty.
pub fn valid_header_value(name: &str, value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 4096 || !value.bytes().all(|b| (0x20..0x7f).contains(&b) || b == b'\t') {
        return Err(format!("the value of {name} is empty, too long, or has a character a header cannot have"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_https_or_loopback_and_never_holds_a_secret() {
        assert!(check_url("https://gozd.example/mcp", false).is_ok());
        assert!(check_url("https://gozd.example/mcp?workspace=7&page=2", false).is_ok(), "a plain query is allowed");
        assert!(check_url("http://127.0.0.1:9000/mcp", true).is_ok() && check_url("http://localhost:9/m", true).is_ok());
        for (url, word) in [
            ("http://gozd.example/mcp", "https://"),
            ("ftp://x.example/", "https://"),
            ("not a url", "https://"),
            ("https://u:p@gozd.example/", "user:password"),
            ("https://gozd.example/mcp#frag", "# part"),
            ("https://gozd.example/mcp?api_key=1", "put it in a header"),
            ("https://gozd.example/mcp?Access_Token=1", "put it in a header"),
            ("https://gozd.example/mcp?x=1&auth=2", "put it in a header"),
            ("https://gozd.example/mcp?signature=2", "put it in a header"),
            ("https://gozd.example/mcp?bearer=2", "put it in a header"),
        ] {
            let e = check_url(url, true).unwrap_err();
            assert!(e.contains(word), "{url}: {e}");
        }
    }

    #[test]
    fn a_local_address_needs_the_owners_tick() {
        for url in ["http://127.0.0.1:1/m", "http://localhost:1/m", "http://[::1]:1/m", "https://10.0.0.5/mcp", "https://192.168.1.4/mcp", "https://nas.local/mcp", "https://169.254.1.1/m", "http://127.1/m"] {
            assert!(check_url(url, false).unwrap_err().contains("on my network"), "{url}");
        }
        assert!(check_url("https://10.0.0.5/mcp", true).is_ok(), "https to a private address with the tick");
        assert!(check_url("http://10.0.0.5/mcp", true).is_err(), "plain http is for loopback only, tick or not");
        assert!(is_loopback_host("127.0.0.1") && is_loopback_host("a.localhost") && !is_loopback_host("10.0.0.1") && !is_loopback_host("example.com"));
    }

    #[test]
    fn header_names_are_tokens_and_the_transports_own_are_refused() {
        for ok in ["Authorization", "X-Api-Key", "x_token", "X.Y"] {
            assert!(valid_header_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "A B", "A:B", "A\nB", "Ü"] {
            assert!(valid_header_name(bad).is_err(), "{bad:?}");
        }
        for own in ["Host", "content-length", "Content-Type", "ACCEPT", "Mcp-Session-Id", "mcp-protocol-version", "Connection", "Transfer-Encoding", "Cookie"] {
            assert!(valid_header_name(own).unwrap_err().contains("set by KAgent"), "{own}");
        }
        assert!(valid_header_value("A", "Bearer abc.def").is_ok());
        for bad in ["", "a\nb", "a\rb", "a\0b", "é"] {
            assert!(valid_header_value("A", bad).is_err(), "{bad:?}");
        }
    }
}
