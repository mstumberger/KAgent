//! Read now (mail-watch.md section 6 rule 5): the owner's act on a message that was claimed and never read, or whose reading failed.
//! Nothing reads a message twice by itself. The message is fetched again by its number and is read only when it is still the message
//! that was claimed and passes today's tests of sections 4 and 5. One reading of a message at a time (`reading.rs`), in a task of its own:
//! an asker who goes away does not end it.

use std::future::pending;
use std::sync::Arc;

use chrono::Duration;
use kagent_core::audit::remote;
use kagent_core::workflow::event::sha256_hex;

use super::claim::{Receipt, ReceiptState};
use super::gate::{self, MAX_HEADER_BYTES};
use super::imap::Error;
use super::look::{Incoming, LARGE, MAX_AGE_HOURS, MAX_SIZE, OLD};
use super::run::open;
use super::service::{MailWatches, NOT_THERE};
use super::store::Refusal;
use super::Watch;

pub const NO_RECEIPT: &str = "there is no such message of this watch";
pub const UNSIGNED: &str = "the watch does not carry KAgent's signature: save it again first";
pub const BUSY: &str = "this message is being read right now. Wait until that is done.";
pub const BROKE: &str = "the reading stopped because of an error in KAgent. The message can be read again.";
pub const WAS_READ: &str = "this message was read already";
pub const RESET: &str = "the mail server numbered the mailbox anew since then, so the message cannot be found again";
pub const GONE_NOW: &str = "the message is not in the mailbox any more";
pub const CHANGED: &str = "the message with this number is not the one that was claimed";

fn conflict(why: &str) -> Refusal {
    Refusal::Conflict(why.to_string())
}

fn lost(e: Error) -> Refusal {
    match e {
        Error::Refused => Refusal::Failed("the server refused the user name and password".into()),
        Error::Failed(why) if why == super::imap::GONE => conflict(GONE_NOW),
        Error::Failed(why) => Refusal::Failed(why),
    }
}

impl MailWatches {
    /// Read the message of the receipt `hash` now. The receipt as it is after.
    pub async fn read_now(self: &Arc<Self>, id: &str, hash: &str) -> Result<Receipt, Refusal> {
        let watch = self.store.get(id).ok_or_else(|| Refusal::NotFound(NOT_THERE.into()))?;
        if watch.problem.is_some() {
            return Err(conflict(UNSIGNED));
        }
        let key = self.shelf.receipts.list(id).into_iter().map(|r| r.key).find(|key| sha256_hex(key.as_bytes()) == hash).ok_or_else(|| Refusal::NotFound(NO_RECEIPT.into()))?;
        let mark = self.shelf.reading.enter(&key).ok_or_else(|| conflict(BUSY))?;
        let (me, by) = (self.clone(), remote::current());
        let stay = by.as_ref().map(|by| by.stay.clone());
        let work = async move {
            // Held to the very end, also by a panic.
            let _mark = mark;
            // A phone that is revoked ends its reading, as it ended with its request before (remote.md section 10.1).
            let revoked = async {
                match &stay {
                    Some(stay) => stay.over().await,
                    None => pending().await,
                }
            };
            tokio::select! {
                biased;
                () = revoked => Err(conflict(remote::REVOKED)),
                done = me.read_claimed(&watch, &key) => done,
            }
        };
        tokio::spawn(remote::scope(by, work)).await.unwrap_or_else(|e| {
            tracing::error!(watch = %id, "the reading of a message broke: {e}");
            Err(Refusal::Failed(BROKE.into()))
        })
    }

    /// The reading itself; the caller holds the mark of `key`. Only now is the state of the receipt read: one that ended just before is seen.
    async fn read_claimed(&self, watch: &Watch, key: &str) -> Result<Receipt, Refusal> {
        let id = watch.id.as_str();
        let mut receipt = self.shelf.receipts.get(id, key).ok_or_else(|| Refusal::NotFound(NO_RECEIPT.into()))?;
        if receipt.state == ReceiptState::Read {
            return Err(conflict(WAS_READ));
        }
        self.change_line(id, "read now");
        let mut open = open(watch, &self.dial, self.passwords.as_ref(), &self.shelf.states).await.map_err(lost)?;
        if open.mailbox.uidvalidity != receipt.uidvalidity {
            return Err(conflict(RESET));
        }
        let meta = open.client.meta(receipt.uid).await.map_err(lost)?;
        let now = (self.shelf.now)();
        if now.signed_duration_since(meta.arrived) > Duration::hours(MAX_AGE_HOURS) {
            return Err(conflict(OLD));
        }
        if meta.size > MAX_SIZE {
            return Err(conflict(LARGE));
        }
        let headers = open.client.header(receipt.uid, MAX_HEADER_BYTES).await.map_err(lost)?.ok_or_else(|| conflict(gate::BAD_HEADERS))?;
        if sha256_hex(&headers) != receipt.payload_hash {
            return Err(conflict(CHANGED));
        }
        let sender = gate::decide(watch, &headers).map_err(|no| conflict(no.reason))?;
        let raw = open.client.whole(receipt.uid, MAX_SIZE as usize).await.map_err(lost)?.ok_or_else(|| conflict(LARGE))?;
        let read = self.shelf.reader.read(watch, &Incoming { sender: &sender, arrived: meta.arrived, raw: &raw, key: &receipt.key }).await;
        match read {
            Ok(session) => (receipt.state, receipt.session, receipt.reason) = (ReceiptState::Read, session, None),
            Err(why) => (receipt.state, receipt.reason) = (ReceiptState::Failed, Some(why.to_string())),
        }
        self.shelf.receipts.save(id, &receipt).map_err(|e| Refusal::Failed(format!("the receipt could not be updated: {e}")))?;
        Ok(receipt)
    }
}
