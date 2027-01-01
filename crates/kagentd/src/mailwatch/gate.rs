//! The sender and the proof (mail-watch.md section 5), from the header block alone and before anything of the body is fetched. Pure.
//! It is strict on purpose: a `From` that is not one plain address, or a proof it cannot read, is a no. A message never passes because
//! this reader understood it differently than the mail server did.

use super::authres;
use super::{plain_address, Watch};
use crate::tasks::store::policy::Word;

pub const NOT_ALLOWED: &str = "not an allowed sender";
pub const NOT_PROVEN: &str = "sender not proven";
pub const NOT_ONE_FROM: &str = "not exactly one From address";
pub const BAD_HEADERS: &str = "the headers cannot be read";

/// The most header bytes of a message that are fetched and read.
pub const MAX_HEADER_BYTES: usize = 64 * 1024;

/// Why a message is not read: the decision and its fixed reason. Never a word of the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reject {
    pub word: Word,
    pub reason: &'static str,
}

const fn reject(word: Word, reason: &'static str) -> Reject {
    Reject { word, reason }
}

/// The headers in the order of the message, top first: the name in lower case and the unfolded value. None: not a header block.
pub fn headers(block: &[u8]) -> Option<Vec<(String, String)>> {
    if block.len() > MAX_HEADER_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(block);
    let mut all: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            // A folded line belongs to the header above; the first line of a block cannot be one.
            all.last_mut()?.1.push_str(line);
            continue;
        }
        let (name, value) = line.split_once(':')?;
        if name.is_empty() || !name.bytes().all(|b| (33..127).contains(&b)) {
            return None;
        }
        all.push((name.to_ascii_lowercase(), value.to_string()));
    }
    Some(all)
}

/// The one address of a `From` value: `local@domain`, or a name and `<local@domain>`. A list, a group, a comment, a second address or
/// an address in another form gives none.
pub fn one_address(value: &str) -> Option<String> {
    let value = value.trim();
    let (mut quoted, mut escaped, mut open, mut close) = (false, false, None, None);
    for (at, c) in value.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            _ if quoted => {}
            ',' | ';' | ':' | '(' | ')' => return None,
            '<' if open.is_none() => open = Some(at),
            '>' if open.is_some() && close.is_none() => close = Some(at),
            '<' | '>' => return None,
            c if c.is_control() => return None,
            _ => {}
        }
    }
    if quoted || escaped {
        return None;
    }
    let address = match (open, close) {
        (Some(open), Some(close)) if close == value.len() - 1 => &value[open + 1..close],
        (None, None) if !value.contains(['"', ' ', '\t']) => value,
        _ => return None,
    };
    plain_address(address).then(|| address.to_ascii_lowercase())
}

/// The address of the sender of a message that passes, in lower case.
pub fn decide(watch: &Watch, block: &[u8]) -> Result<String, Reject> {
    let all = headers(block).ok_or(reject(Word::InvalidMessage, BAD_HEADERS))?;
    let named = |name: &'static str| all.iter().filter(move |(n, _)| n == name).map(|(_, v)| v.as_str());
    let mut from = named("from");
    let address = match (from.next(), from.next()) {
        (Some(value), None) => one_address(value).ok_or(reject(Word::InvalidMessage, NOT_ONE_FROM))?,
        _ => return Err(reject(Word::InvalidMessage, NOT_ONE_FROM)),
    };
    if watch.sender(&address).is_none() {
        return Err(reject(Word::Filtered, NOT_ALLOWED));
    }
    let domain = address.rsplit_once('@').map(|(_, d)| d).unwrap_or_default();
    let server = watch.auth.server.to_ascii_lowercase();
    // Top first: the owner's server writes its header above what it received, so only its topmost counts. A header above it that cannot
    // be read may be that one: then nothing is proven.
    for value in named("authentication-results") {
        let Some(results) = authres::parse(value) else { break };
        if results.server != server {
            continue;
        }
        return match results.dmarc {
            Some((result, Some(of))) if result == "pass" && of == domain => Ok(address),
            _ => Err(reject(Word::Filtered, NOT_PROVEN)),
        };
    }
    Err(reject(Word::Filtered, NOT_PROVEN))
}
