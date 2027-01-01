//! What a log line becomes (security-checks.md section 19.3; security work): fixed fields, and no text of the line. A test reads this
//! file and fails on a field that could hold text.

use std::net::IpAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    Failed,
    Accepted,
    /// An account the server does not have was asked for.
    Invalid,
    /// The connection ended before the login did: all a key-only server writes of a refused key.
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoginEvent {
    /// Seconds since 1970, by the server's clock.
    pub at: u64,
    pub outcome: Login,
    pub source: IpAddr,
    /// A keyed hash of the account name.
    pub account: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Post,
    Put,
    Delete,
    Options,
    Patch,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathClass {
    Sensitive,
    Login,
    /// The last segment is digits: the number, and a keyed hash of what stands before it.
    Numbered { number: u64, under: u64 },
    Listing,
    /// One of the server's decoy paths (section 19.8).
    Decoy,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebEvent {
    pub at: u64,
    pub source: IpAddr,
    pub method: Method,
    pub status: u16,
    pub bytes: u64,
    pub class: PathClass,
}
