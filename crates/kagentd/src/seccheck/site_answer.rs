//! What a request of a site check asks and what is kept of its answer (security-checks.md sections 17.1 and 17.2): the types of
//! `site_fetch`. It opens no connection.

use crate::net::guard::clean;

/// A marker of a file's kind: tested on the first bytes in memory, which are then dropped.
pub type Marker = fn(&[u8]) -> bool;

/// One request. It names no host: that is the session's. There is no method but GET and HEAD, no body and no header but the origin.
pub struct Request<'a> {
    /// Plain http on port 80.
    pub plain: bool,
    pub head: bool,
    pub path: &'a str,
    pub foreign_origin: bool,
    pub markers: &'a [Marker],
}

impl<'a> Request<'a> {
    pub fn get(path: &'a str) -> Self {
        Self { plain: false, head: false, path, foreign_origin: false, markers: &[] }
    }
}

/// A cookie's name and flags; its value is never read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cookie {
    pub name: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: bool,
}

/// Where a redirect points; nothing else of its address is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub https: bool,
    pub host: String,
}

/// What is kept of an answer (R4). There is no body here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub status: u16,
    pub values: Vec<(&'static str, String)>,
    pub cookies: Vec<Cookie>,
    pub redirect: Option<Redirect>,
    pub length: Option<u64>,
    pub content_type: String,
    /// One per marker of the request.
    pub hits: Vec<bool>,
}

impl Page {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.values.iter().find(|v| v.0 == name).map(|v| v.1.as_str())
    }

    /// Whether the answer is a challenge to the visitor, not the page.
    pub fn challenged(&self) -> bool {
        self.header("cf-mitigated").is_some_and(|v| v.eq_ignore_ascii_case("challenge"))
    }

    /// The other host a redirect names, when it is not `host`.
    pub fn moved_to(&self, host: &str) -> Option<&str> {
        self.redirect.as_ref().map(|to| to.host.as_str()).filter(|to| !to.eq_ignore_ascii_case(host))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    V12,
    V13,
}

/// What a certificate says, read at the handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cert {
    pub subject: String,
    pub issuer: String,
    pub not_before: i64,
    pub not_after: i64,
    pub name_matches: bool,
    pub self_signed: bool,
    pub trusted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shake {
    Accepted(Cert),
    /// The server said no to this version, with an alert or by what it offered.
    Refused,
}

/// Why a request gave nothing. `limit`: a rule of the budget ended it, which ends the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    pub limit: bool,
    pub why: String,
}

pub fn limit(why: impl Into<String>) -> Fail {
    Fail { limit: true, why: why.into() }
}

/// A cookie's name and flags. A part with no `=` could be a value, so it names nothing.
pub fn cookie(header: &[u8]) -> Cookie {
    let mut parts = header.split(|b| *b == b';');
    let first = parts.next().unwrap_or_default();
    let name = first.iter().position(|b| *b == b'=').map(|at| clean::line(&String::from_utf8_lossy(&first[..at]), 64)).filter(|n| !n.is_empty());
    let mut out = Cookie { name: name.unwrap_or_else(|| "(unnamed)".into()), secure: false, http_only: false, same_site: false };
    for part in parts {
        let key = part.split(|b| *b == b'=').next().unwrap_or_default().trim_ascii();
        out.secure |= key.eq_ignore_ascii_case(b"secure");
        out.http_only |= key.eq_ignore_ascii_case(b"httponly");
        out.same_site |= key.eq_ignore_ascii_case(b"samesite");
    }
    out
}
