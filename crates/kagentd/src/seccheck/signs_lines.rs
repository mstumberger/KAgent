//! One log line into fixed fields (security-checks.md section 19.3; security work). The line is written in part by the attacker: it is
//! data, a source is only an address the standard library parses, and nothing of the line leaves this file but what `signs_event` holds.

use std::net::IpAddr;

use chrono::DateTime;

use super::signs_class::{class, Keys};
use super::signs_cursor::stamp;
use super::signs_event::{Login, LoginEvent, Method, PathClass, WebEvent};

pub const LINE_MAX: usize = 8 * 1024;

/// The ways of login whose line ends right after the address, so the last ` from ` is sshd's own. After the others stands text of the
/// client's key, so they are read only when the line has one ` from `.
const ENDS_AT_ADDRESS: [&str; 3] = ["password", "none", "keyboard-interactive/pam"];
const WITH_MORE: [&str; 3] = ["publickey", "hostbased", "gssapi-with-mic"];

#[derive(Debug, PartialEq, Eq)]
pub enum Parsed<T> {
    Event(T),
    /// A line of the log that is no login.
    Other,
    Unparsed,
}

fn address(text: &str) -> Option<IpAddr> {
    text.parse::<IpAddr>().ok().map(|a| a.to_canonical())
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `<account> from <address> port <n> [ssh2]`: the account's name and the address. `strict`: the line ends here.
fn account_from(rest: &str, strict: bool, ssh2: bool) -> Option<(&str, IpAddr)> {
    if !strict && rest.matches(" from ").count() != 1 {
        return None;
    }
    let (name, tail) = rest.rsplit_once(" from ")?;
    let mut words = tail.split(' ');
    let source = address(words.next()?)?;
    if words.next()? != "port" || !digits(words.next()?) {
        return None;
    }
    if ssh2 {
        let protocol = words.next()?;
        if !(protocol == "ssh2" || (!strict && protocol == "ssh2:")) {
            return None;
        }
    }
    if strict && words.next().is_some_and(|w| w != "[preauth]") {
        return None;
    }
    Some((name, source))
}

/// What sshd's own message says: the outcome, the account and the address.
fn message(text: &str) -> Option<Option<(Login, &str, IpAddr)>> {
    if let Some(rest) = text.strip_prefix("Invalid user ") {
        return Some(account_from(rest, true, false).map(|(name, source)| (Login::Invalid, name, source)));
    }
    let (outcome, rest) = match text.split_once(' ')? {
        ("Failed", rest) => (Login::Failed, rest),
        ("Accepted", rest) => (Login::Accepted, rest),
        _ => return None,
    };
    let (way, rest) = rest.split_once(" for ")?;
    let strict = ENDS_AT_ADDRESS.contains(&way);
    if !strict && !WITH_MORE.contains(&way) {
        return None;
    }
    let rest = if outcome == Login::Failed { rest.strip_prefix("invalid user ").unwrap_or(rest) } else { rest };
    Some(account_from(rest, strict, true).map(|(name, source)| (outcome, name, source)))
}

/// A `short-iso` line of the journal. Only a message that begins with sshd's own words counts, so an account name cannot make one.
pub fn login(line: &[u8], keys: &Keys) -> Parsed<LoginEvent> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let Some(at) = (line.len() <= LINE_MAX).then(|| stamp(line)).flatten() else { return Parsed::Unparsed };
    let text = String::from_utf8_lossy(line);
    let mut words = text.splitn(3, ' ');
    let Some((tag, said)) = words.nth(2).and_then(|rest| rest.split_once(": ")) else { return Parsed::Other };
    if !tag.starts_with("sshd") {
        return Parsed::Other;
    }
    match message(said) {
        Some(Some((outcome, name, source))) => Parsed::Event(LoginEvent { at, outcome, source, account: keys.hash(name) }),
        Some(None) => Parsed::Unparsed,
        None => Parsed::Other,
    }
}

fn method(word: &str) -> Method {
    match word {
        "GET" => Method::Get,
        "HEAD" => Method::Head,
        "POST" => Method::Post,
        "PUT" => Method::Put,
        "DELETE" => Method::Delete,
        "OPTIONS" => Method::Options,
        "PATCH" => Method::Patch,
        _ => Method::Other,
    }
}

/// `addr - user [time] "request" status bytes "referer" "agent"`. nginx writes a quote inside a value as `\x22`, so the quotes of the
/// line are its own; the user name stands before the time and may hold anything else.
fn combined(text: &str, keys: &Keys) -> Option<WebEvent> {
    let (head, rest) = text.split_once('"')?;
    let head = head.strip_suffix("] ")?;
    let time = &head[head.rfind('[')? + 1..];
    let at = u64::try_from(DateTime::parse_from_str(time, "%d/%b/%Y:%H:%M:%S %z").ok()?.timestamp()).ok()?;
    let source = address(head.split(' ').next()?)?;
    let (request, rest) = rest.split_once('"')?;
    let mut words = rest.strip_prefix(' ')?.splitn(3, ' ');
    let (status, bytes, quoted) = (words.next()?, words.next()?, words.next()?);
    if status.len() != 3 || !digits(status) || !(digits(bytes) || bytes == "-") {
        return None;
    }
    if !quoted.starts_with('"') || !quoted.ends_with('"') || quoted.matches('"').count() != 4 {
        return None;
    }
    let mut parts = request.split(' ');
    let (method, class) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(m), Some(target), Some(protocol), None) if protocol.starts_with("HTTP/") => (method(m), class(target, keys)),
        _ => (Method::Other, PathClass::Other),
    };
    Some(WebEvent { at, source, method, status: status.parse().ok()?, bytes: bytes.parse().unwrap_or(0), class })
}

pub fn web(line: &[u8], keys: &Keys) -> Parsed<WebEvent> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    if line.len() > LINE_MAX {
        return Parsed::Unparsed;
    }
    combined(&String::from_utf8_lossy(line), keys).map_or(Parsed::Unparsed, Parsed::Event)
}
