//! One look at a mailbox (mail-watch.md sections 4 to 6): which messages are new, and for each, in order, the tests that can say no
//! before anything of its body is fetched: age, size, the sender, the proof, the pause, the day's limit, the claim.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Duration, FixedOffset, Local};
use kagent_core::workflow::event::sha256_hex;
use tokio::io::{AsyncRead, AsyncWrite};

use super::claim::{key, Claim, ReceiptState, Receipts};
use super::gate::{self, BAD_HEADERS, MAX_HEADER_BYTES};
use super::imap::{Client, Error, Mailbox, GONE};
use super::log::Log;
use super::reading::Reading;
use super::state::{mark, Seen, States};
use super::Watch;
use crate::tasks::store::policy::Word;

/// A message that arrived longer ago is not read (by the server's arrival time, never the sender's `Date`).
pub const MAX_AGE_HOURS: i64 = 48;
/// A larger message is not fetched at all.
pub const MAX_SIZE: u64 = 1024 * 1024;
/// The most messages one look handles; more are not read later either.
pub const MAX_PER_LOOK: usize = 20;

pub const OLD: &str = "older than 48 hours";
pub const LARGE: &str = "larger than 1 MiB";
pub const MANY: &str = "more new messages at once than one look reads";
pub const PAUSE: &str = "the pause after the last message is not over";
pub const DAY: &str = "the most messages of a day were read";
pub const AGAIN: &str = "this message was claimed before";
pub const OTHER: &str = "this message's number was claimed before with other headers";

pub const NOT_FETCHED: &str = "the message could not be fetched";

/// A claimed message as the reader gets it.
pub struct Incoming<'a> {
    /// The one address of `From`, which is on the watch's list and proven.
    pub sender: &'a str,
    /// When the owner's server received it.
    pub arrived: DateTime<FixedOffset>,
    /// The whole message as the server holds it.
    pub raw: &'a [u8],
    /// The key of its receipt.
    pub key: &'a str,
}

/// What reads a claimed message. `Ok`: the conversation its answer is in, or none when there was nothing to tell. `Err`: a fixed sentence.
#[async_trait]
pub trait Reader: Send + Sync {
    async fn read(&self, watch: &Watch, mail: &Incoming<'_>) -> Result<Option<String>, &'static str>;
}

/// What a look writes to and asks.
pub struct Shelf {
    pub receipts: Receipts,
    pub log: Log,
    pub states: States,
    pub now: Arc<dyn Fn() -> DateTime<Local> + Send + Sync>,
    pub reader: Arc<dyn Reader>,
    /// The messages that are being read now, by a look or by Read now.
    pub reading: Reading,
}

/// Look once. The first look of a mailbox, of another account or after the server reset the mailbox records where it stands and reads nothing.
pub async fn look<S: AsyncRead + AsyncWrite + Unpin>(client: &mut Client<S>, watch: &Watch, mailbox: Mailbox, shelf: &Shelf) -> Result<(), Error> {
    let account = mark(&watch.account);
    let mut seen = match shelf.states.get(&watch.id) {
        Some(seen) if seen.account == account && seen.uidvalidity == mailbox.uidvalidity => seen,
        _ => {
            let baseline = Seen { account, uidvalidity: mailbox.uidvalidity, next: mailbox.uidnext, refused: 0 };
            return shelf.states.save(&watch.id, &baseline).map_err(|_| "what was seen could not be stored".into());
        }
    };
    let found = client.new_from(seen.next, MAX_PER_LOOK).await?;
    let new = &found.uids;
    if new.len() > MAX_PER_LOOK {
        shelf.log.note(&watch.id, (shelf.now)(), Word::TooMany, MANY, None);
    }
    for uid in new.iter().take(MAX_PER_LOOK) {
        one(client, watch, mailbox.uidvalidity, *uid, shelf).await?;
        seen.next = uid.saturating_add(1);
        shelf.states.save(&watch.id, &seen).map_err(|_| "what was seen could not be stored")?;
    }
    // Too many at once: everything up to the newest is passed over, as one flood. Else what was looked at is behind us, also
    // ranges that held no message (numbers of messages that were moved away).
    let after = if new.len() > MAX_PER_LOOK { found.top.saturating_add(1) } else { found.next };
    if after > seen.next {
        seen.next = after;
        shelf.states.save(&watch.id, &seen).map_err(|_| "what was seen could not be stored")?;
    }
    Ok(())
}

/// One new message. `Err` is a failure of the connection or the disk: the look ends and the message comes again at the next one.
async fn one<S: AsyncRead + AsyncWrite + Unpin>(client: &mut Client<S>, watch: &Watch, uidvalidity: u32, uid: u32, shelf: &Shelf) -> Result<(), Error> {
    let now = (shelf.now)();
    let note = |word: Word, reason: &str, key: Option<String>| shelf.log.note(&watch.id, now, word, reason, key);
    let meta = match client.meta(uid).await {
        Ok(meta) => meta,
        // Deleted between the search and now.
        Err(Error::Failed(why)) if why == GONE => return Ok(()),
        Err(e) => return Err(e),
    };
    if now.signed_duration_since(meta.arrived) > Duration::hours(MAX_AGE_HOURS) {
        note(Word::TooOld, OLD, None);
        return Ok(());
    }
    if meta.size > MAX_SIZE {
        note(Word::TooLarge, LARGE, None);
        return Ok(());
    }
    let Some(headers) = client.header(uid, MAX_HEADER_BYTES).await? else {
        note(Word::InvalidMessage, BAD_HEADERS, None);
        return Ok(());
    };
    let sender = match gate::decide(watch, &headers) {
        Ok(sender) => sender,
        Err(no) => {
            note(no.word, no.reason, None);
            return Ok(());
        }
    };
    let key = key(&watch.id, uidvalidity, uid);
    if shelf.receipts.last(&watch.id).is_some_and(|last| now.signed_duration_since(last) < Duration::seconds(watch.policy.cooldown_sec.into())) {
        note(Word::Cooldown, PAUSE, Some(key));
        return Ok(());
    }
    if shelf.receipts.today(&watch.id, now) >= watch.policy.max_per_day as usize {
        note(Word::DailyLimit, DAY, Some(key));
        return Ok(());
    }
    // The mark comes before the receipt and stays to the end, so nobody finds a claimed receipt whose first reading is about to start.
    let mark = shelf.reading.enter(&key);
    let claim = match mark {
        Some(_) => shelf.receipts.claim(&watch.id, uidvalidity, uid, &headers, now).map_err(|_| "a receipt could not be written, so the message is not read")?,
        // Read now reads it at this moment: it was claimed before. With no receipt there the message comes again at the next look.
        None => shelf.receipts.found(&watch.id, &key, &sha256_hex(&headers)).ok_or("the message is being read")?,
    };
    let mut receipt = match claim {
        Claim::Mine(receipt) => *receipt,
        Claim::Duplicate => {
            note(Word::Duplicate, AGAIN, Some(key));
            return Ok(());
        }
        Claim::Mismatch => {
            note(Word::PayloadMismatch, OTHER, Some(key));
            return Ok(());
        }
    };
    // Only now is anything of the body fetched. A message that cannot be fetched stays claimed and is not tried again.
    let raw = client.whole(uid, MAX_SIZE as usize).await;
    let read = match &raw {
        Ok(Some(raw)) => shelf.reader.read(watch, &Incoming { sender: &sender, arrived: meta.arrived, raw, key: &key }).await,
        Ok(None) => Err(LARGE),
        Err(_) => Err(NOT_FETCHED),
    };
    match read {
        Ok(session) => (receipt.state, receipt.session) = (ReceiptState::Read, session),
        Err(why) => {
            (receipt.state, receipt.reason) = (ReceiptState::Failed, Some(why.to_string()));
            note(Word::Failed, why, Some(key));
        }
    }
    // The claim is on the disk already: a receipt that cannot be updated stays "claimed, never read", and the message is not read again.
    if let Err(e) = shelf.receipts.save(&watch.id, &receipt) {
        tracing::warn!(watch = %watch.id, "a receipt could not be updated: {e}");
    }
    raw.map(|_| ())
}
