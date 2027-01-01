//! Check (mail-watch.md section 10): connect, log in, open the mailbox and read the headers of the newest message only. It tells whether
//! the owner's mail server writes the header the proof of section 5 needs. It shows no subject and no address.

use serde::Serialize;

use super::gate::{self, MAX_HEADER_BYTES};
use super::imap::Error;
use super::run::{open, Passwords};
use super::state::States;
use super::wire::Dial;
use super::{authres, Watch};

pub const EMPTY: &str = "the mailbox is empty: send yourself a message from another account, then check again";
pub const NO_HEADER: &str = "the newest message has no Authentication-Results header of this server name: the name is another, or the server does not write one";
pub const REFUSED: &str = "the server refused the user name and password";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    /// The login worked and the newest message carries a header of the server's name.
    pub passed: bool,
    pub connected: bool,
    /// Why not, in a fixed sentence or the connection's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The server tells of new mail by itself; without it the mailbox is asked every `pollSeconds`.
    pub idle: bool,
    /// How many `Authentication-Results` headers of the server's name the newest message has.
    pub headers: usize,
    /// The `dmarc` result of the topmost of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dmarc: Option<String>,
}

fn why(e: Error) -> String {
    match e {
        Error::Refused => REFUSED.into(),
        Error::Failed(why) => why,
    }
}

fn failed(connected: bool, idle: bool, reason: impl Into<String>) -> Checked {
    Checked { connected, idle, reason: Some(reason.into()), ..Checked::default() }
}

pub async fn check(watch: &Watch, dial: &Dial, passwords: &dyn Passwords, states: &States) -> Checked {
    let mut open = match open(watch, dial, passwords, states).await {
        Ok(open) => open,
        Err(e) => return failed(false, false, why(e)),
    };
    let idle = open.idle;
    // `n:*` always names the newest message, so one before the next number finds it.
    let newest = match open.client.search_from(open.mailbox.uidnext.saturating_sub(1).max(1)).await {
        Ok(found) => found.into_iter().max(),
        Err(e) => return failed(true, idle, why(e)),
    };
    let Some(uid) = newest else { return failed(true, idle, EMPTY) };
    let block = match open.client.header(uid, MAX_HEADER_BYTES).await {
        Ok(Some(block)) => block,
        Ok(None) => return failed(true, idle, gate::BAD_HEADERS),
        Err(e) => return failed(true, idle, why(e)),
    };
    let Some(all) = gate::headers(&block) else { return failed(true, idle, gate::BAD_HEADERS) };
    let server = watch.auth.server.to_ascii_lowercase();
    let ours: Vec<authres::Results> = all.iter().filter(|(name, _)| name == "authentication-results").filter_map(|(_, value)| authres::parse(value)).filter(|r| r.server == server).collect();
    if ours.is_empty() {
        return failed(true, idle, NO_HEADER);
    }
    let dmarc = ours[0].dmarc.as_ref().map(|(result, _)| result.clone());
    Checked { passed: true, connected: true, reason: None, idle, headers: ours.len(), dmarc }
}
