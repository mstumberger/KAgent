//! Pure helpers of the sign-in (mcp-client.md section 9): the canonical URI of a server (9.6), the parameters of a `WWW-Authenticate`
//! header (9.4 step 2), the well-known address of an authorization server's metadata (9.4 step 3) and the https rule (9.3).

use reqwest::Url;

use super::super::remote::is_loopback_host;
use crate::web::guard::host_of;

/// The longest value of a `WWW-Authenticate` parameter that is read.
pub const MAX_PARAM: usize = 2048;

/// `scheme://host[:port]`, the default port left out: the form every origin is shown and compared in.
pub fn origin_of(url: &Url) -> String {
    url.origin().ascii_serialization()
}

/// The canonical URI of the server (9.6): the configured URL with scheme and host in lower case, no default port, no fragment, and a
/// path that is only `/` dropped. A trailing slash of a longer path is kept: the owner wrote it.
pub fn canonical_resource(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if !raw.contains("://") {
        return Err("the address has no scheme (https://...)".into());
    }
    if raw.contains('#') {
        return Err("the address has a # part, which a resource never has".into());
    }
    let url = Url::parse(raw).map_err(|_| "the address is not a URL".to_string())?;
    if url.scheme() != "https" && url.scheme() != "http" {
        return Err("the address is not http or https".into());
    }
    let host = url.host_str().ok_or("the address has no host")?;
    let mut out = format!("{}://{}", url.scheme(), host.to_ascii_lowercase());
    if let Some(port) = url.port() {
        out.push_str(&format!(":{port}"));
    }
    let path = url.path();
    if path != "/" || url.query().is_some() {
        out.push_str(path);
    }
    if let Some(q) = url.query() {
        out.push('?');
        out.push_str(q);
    }
    Ok(out)
}

/// What the `Bearer` challenge of a `401` names (RFC 6750 section 3 syntax, not read today).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Challenge {
    pub resource_metadata: Option<String>,
    pub scope: Option<String>,
}

fn tchar(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c)
}

/// Every challenge of the header values: `(scheme, [(name, value)])`, names in lower case.
fn challenges(values: &[String]) -> Vec<(String, Vec<(String, String)>)> {
    let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for value in values {
        let chars: Vec<char> = value.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            while i < chars.len() && (chars[i] == ' ' || chars[i] == ',' || chars[i] == '\t') {
                i += 1;
            }
            let start = i;
            while i < chars.len() && tchar(chars[i]) {
                i += 1;
            }
            if i == start {
                i += 1;
                continue;
            }
            let token: String = chars[start..i].iter().collect();
            let mut j = i;
            while j < chars.len() && chars[j] == ' ' {
                j += 1;
            }
            if j < chars.len() && chars[j] == '=' {
                // A parameter of the current challenge, or the `==` padding of a token68.
                i = j + 1;
                if i < chars.len() && chars[i] == '=' {
                    while i < chars.len() && chars[i] == '=' {
                        i += 1;
                    }
                    continue;
                }
                while i < chars.len() && chars[i] == ' ' {
                    i += 1;
                }
                let mut v = String::new();
                if i < chars.len() && chars[i] == '"' {
                    i += 1;
                    while i < chars.len() && chars[i] != '"' {
                        if chars[i] == '\\' && i + 1 < chars.len() {
                            i += 1;
                        }
                        v.push(chars[i]);
                        i += 1;
                    }
                    i += 1;
                } else {
                    while i < chars.len() && chars[i] != ',' && chars[i] != ' ' {
                        v.push(chars[i]);
                        i += 1;
                    }
                }
                if let Some(last) = out.last_mut() {
                    last.1.push((token.to_ascii_lowercase(), v));
                }
            } else {
                out.push((token, Vec::new()));
                i = j;
            }
        }
    }
    out
}

/// The `Bearer` challenge's `resource_metadata` and `scope`; another scheme's parameters are skipped, a value over the cap is not read.
pub fn parse_challenge(values: &[String]) -> Challenge {
    let mut found = Challenge::default();
    for (scheme, params) in challenges(values) {
        if !scheme.eq_ignore_ascii_case("bearer") {
            continue;
        }
        for (name, value) in params {
            if value.is_empty() || value.len() > MAX_PARAM || value.chars().any(char::is_control) {
                continue;
            }
            match name.as_str() {
                "resource_metadata" if found.resource_metadata.is_none() => found.resource_metadata = Some(value),
                "scope" if found.scope.is_none() => found.scope = Some(value),
                _ => {}
            }
        }
    }
    found
}

/// The metadata address of an issuer (RFC 8414 section 3, not read today): the well-known name between the host and the issuer's path,
/// a terminating `/` of the path removed.
pub fn well_known(issuer: &Url) -> Url {
    let mut url = issuer.clone();
    let path = issuer.path().trim_end_matches('/');
    url.set_path(&format!("/.well-known/oauth-authorization-server{path}"));
    url.set_query(None);
    url.set_fragment(None);
    url
}

/// An authorization server endpoint MUST use https (facts); plain http to a loopback host only with the test seam (9.3).
pub fn endpoint_ok(url: &Url, http_loopback: bool, what: &str) -> Result<(), String> {
    let host = host_of(url).unwrap_or_default();
    match url.scheme() {
        "https" if !host.is_empty() => Ok(()),
        "http" if http_loopback && is_loopback_host(&host) => Ok(()),
        _ => Err(format!("the {what} of the sign-in server is not an https address, which every sign-in endpoint must be")),
    }
}

/// An endpoint of the metadata as an URL that passes `endpoint_ok`.
pub fn endpoint(raw: &str, http_loopback: bool, what: &str) -> Result<Url, String> {
    let url = Url::parse(raw).map_err(|_| format!("the {what} of the sign-in server is not an address"))?;
    if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
        return Err(format!("the {what} of the sign-in server has a # or a user part"));
    }
    endpoint_ok(&url, http_loopback, what)?;
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canonical_uri_keeps_the_valid_examples_and_refuses_the_invalid_ones() {
        for valid in ["https://mcp.example.com/mcp", "https://mcp.example.com", "https://mcp.example.com:8443", "https://mcp.example.com/server/mcp"] {
            assert_eq!(canonical_resource(valid).unwrap(), valid, "a valid example of the facts is itself");
        }
        assert_eq!(canonical_resource("HTTPS://MCP.Example.COM/mcp").unwrap(), "https://mcp.example.com/mcp", "lower case scheme and host");
        assert_eq!(canonical_resource("https://mcp.example.com/").unwrap(), "https://mcp.example.com", "a bare / is dropped");
        assert_eq!(canonical_resource("https://mcp.example.com:443/mcp").unwrap(), "https://mcp.example.com/mcp", "the default port is dropped");
        assert_eq!(canonical_resource("https://mcp.example.com/mcp/").unwrap(), "https://mcp.example.com/mcp/", "a path the owner ended in / keeps it");
        assert_eq!(canonical_resource("https://mcp.example.com/Mcp?team=7").unwrap(), "https://mcp.example.com/Mcp?team=7", "the path's case and the query stay");
        assert_eq!(canonical_resource("http://127.0.0.1:9000/mcp").unwrap(), "http://127.0.0.1:9000/mcp");
        for invalid in ["mcp.example.com", "mcp.example.com/mcp", "https://mcp.example.com#fragment", "https://mcp.example.com/mcp#x", "ftp://mcp.example.com/"] {
            assert!(canonical_resource(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn the_bearer_challenge_gives_the_metadata_address_and_the_scope() {
        let one = |h: &str| parse_challenge(&[h.to_string()]);
        let c = one(r#"Bearer resource_metadata="https://mcp.example.com/.well-known/oauth-protected-resource", scope="files:read files:write""#);
        assert_eq!(c.resource_metadata.as_deref(), Some("https://mcp.example.com/.well-known/oauth-protected-resource"));
        assert_eq!(c.scope.as_deref(), Some("files:read files:write"));
        let c = one(r#"Basic realm="x", Bearer realm="mcp", error="invalid_token", resource_metadata="https://a.example/m""#);
        assert_eq!(c.resource_metadata.as_deref(), Some("https://a.example/m"), "the Bearer challenge among others");
        assert_eq!(one(r#"Basic resource_metadata="https://evil.example/m""#), Challenge::default(), "another scheme's parameter is not read");
        assert_eq!(one("Bearer resource_metadata=https://a.example/m").resource_metadata.as_deref(), Some("https://a.example/m"), "a token value");
        assert_eq!(one(r#"Bearer resource_metadata="a\"b""#).resource_metadata.as_deref(), Some("a\"b"), "an escape in a quoted value");
        assert_eq!(one("Negotiate abc==, Bearer scope=x").scope.as_deref(), Some("x"), "a token68 before");
        assert_eq!(one(&format!("Bearer resource_metadata=\"{}\"", "a".repeat(MAX_PARAM + 1))).resource_metadata, None, "over the cap");
        assert_eq!(one("Bearer"), Challenge::default());
        assert_eq!(parse_challenge(&["Basic realm=x".into(), "Bearer scope=\"a\"".into()]).scope.as_deref(), Some("a"), "two header lines");
    }

    #[test]
    fn the_metadata_address_puts_the_well_known_name_before_the_issuers_path() {
        let w = |s: &str| well_known(&Url::parse(s).unwrap()).to_string();
        assert_eq!(w("https://auth.example.com"), "https://auth.example.com/.well-known/oauth-authorization-server");
        assert_eq!(w("https://auth.example.com/"), "https://auth.example.com/.well-known/oauth-authorization-server");
        assert_eq!(w("https://auth.example.com/tenant/1"), "https://auth.example.com/.well-known/oauth-authorization-server/tenant/1");
        assert_eq!(w("https://auth.example.com:8443/t/"), "https://auth.example.com:8443/.well-known/oauth-authorization-server/t");
    }

    #[test]
    fn an_endpoint_is_https_and_plain_http_only_to_loopback_with_the_seam() {
        assert!(endpoint("https://auth.example.com/token", false, "token endpoint").is_ok());
        let e = endpoint("http://auth.example.com/token", true, "token endpoint").unwrap_err();
        assert!(e.contains("https"), "{e}");
        assert!(endpoint("http://127.0.0.1:9/token", false, "token endpoint").is_err(), "no seam: refused");
        assert!(endpoint("http://127.0.0.1:9/token", true, "token endpoint").is_ok(), "the seam, loopback");
        assert!(endpoint("https://u:p@auth.example.com/t", false, "x").is_err() && endpoint("not a url", false, "x").is_err());
        assert_eq!(origin_of(&Url::parse("HTTPS://A.Example:443/x?y").unwrap()), "https://a.example");
        assert_eq!(origin_of(&Url::parse("http://127.0.0.1:9000/x").unwrap()), "http://127.0.0.1:9000");
    }
}
