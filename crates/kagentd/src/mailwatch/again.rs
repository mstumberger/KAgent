//! Read now (mail-watch.md section 6 rule 5): the owner's act on a message that was claimed and never read, or whose reading failed.
//! Nothing reads a message twice by itself. The message is fetched again by its number and is read only when it is still the message
//! that was claimed and passes today's tests of sections 4 and 5.

use chrono::Duration;
use kagent_core::workflow::event::sha256_hex;

use super::claim::{Receipt, ReceiptState};
use super::gate::{self, MAX_HEADER_BYTES};
use super::imap::Error;
use super::look::{Incoming, LARGE, MAX_AGE_HOURS, MAX_SIZE, OLD};
use super::run::open;
use super::service::{MailWatches, NOT_THERE};
use super::store::Refusal;

pub const NO_RECEIPT: &str = "there is no such message of this watch";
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
    pub async fn read_now(&self, id: &str, hash: &str) -> Result<Receipt, Refusal> {
        let watch = self.store.get(id).ok_or_else(|| Refusal::NotFound(NOT_THERE.into()))?;
        if watch.problem.is_some() {
            return Err(conflict("the watch does not carry KAgent's signature: save it again first"));
        }
        let mut receipt = self.shelf.receipts.list(id).into_iter().find(|r| sha256_hex(r.key.as_bytes()) == hash).ok_or_else(|| Refusal::NotFound(NO_RECEIPT.into()))?;
        if receipt.state == ReceiptState::Read {
            return Err(conflict(WAS_READ));
        }
        let mut open = open(&watch, &self.dial, self.passwords.as_ref(), &self.shelf.states).await.map_err(lost)?;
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
        let sender = gate::decide(&watch, &headers).map_err(|no| conflict(no.reason))?;
        let raw = open.client.whole(receipt.uid, MAX_SIZE as usize).await.map_err(lost)?.ok_or_else(|| conflict(LARGE))?;
        let read = self.shelf.reader.read(&watch, &Incoming { sender: &sender, arrived: meta.arrived, raw: &raw, key: &receipt.key }).await;
        match read {
            Ok(session) => (receipt.state, receipt.session, receipt.reason) = (ReceiptState::Read, session, None),
            Err(why) => (receipt.state, receipt.reason) = (ReceiptState::Failed, Some(why.to_string())),
        }
        self.shelf.receipts.save(id, &receipt).map_err(|e| Refusal::Failed(format!("the receipt could not be updated: {e}")))?;
        Ok(receipt)
    }
}
