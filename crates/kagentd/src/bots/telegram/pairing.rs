//! Pairing (bots.md section 2): `/start <code>` from the owner's private chat. Nothing here ever answers a wrong code:
//! a wrong, expired, locked or missing code is a stranger's attempt, and gets no reply.

use std::time::SystemTime;

use super::{Bot, PAIRING_LOCK, WRONG_CODES};
use crate::bots::settings::{Pairing, PairingCode, CODE_TTL};
use crate::bots::telegram_api::Message;

impl Bot {
    /// The first correct code pairs the sender and his private chat. `true` when it did.
    pub(super) async fn pair_with(&self, m: &Message, code: &str, now: SystemTime) -> bool {
        let chat = m.chat.id;
        let verdict = {
            let mut inner = self.inner.lock().unwrap();
            let locked = inner.locked_until.is_some_and(|t| t > now);
            match inner.code.as_ref() {
                // Locked: no code is looked at, not even the right one.
                _ if locked => "locked",
                Some(waiting) if waiting.matches(code, now) => {
                    // One use: it goes the moment it is right.
                    inner.code = None;
                    inner.wrong_codes = 0;
                    inner.locked_until = None;
                    "right"
                }
                Some(waiting) if waiting.expired(now) => {
                    inner.code = None;
                    "expired"
                }
                Some(_) => {
                    inner.wrong_codes += 1;
                    if inner.wrong_codes >= WRONG_CODES {
                        // The guesses so far count for nothing: a new code, good from the end of the lock.
                        inner.wrong_codes = 0;
                        inner.locked_until = Some(now + PAIRING_LOCK);
                        let mut fresh = PairingCode::new(now);
                        fresh.expires_at = now + PAIRING_LOCK + CODE_TTL;
                        inner.code = Some(fresh);
                        "locked now"
                    } else {
                        "wrong"
                    }
                }
                None => "no code",
            }
        };
        if verdict != "right" {
            tracing::info!(verdict, "telegram: a pairing attempt that did not pair");
            self.audit(serde_json::json!({"event": "pairing refused", "reason": verdict, "senderId": m.from.as_ref().map(|u| u.id)}));
            return false;
        }
        let from = m.from.clone().unwrap_or_default();
        let pairing = Pairing { bot_username: self.username(), chat_id: chat, user_id: from.id, first_name: from.first_name, paired_at: chrono::DateTime::<chrono::Local>::from(now).to_rfc3339() };
        if let Err(e) = self.pair(pairing) {
            tracing::warn!("telegram: the pairing could not be saved: {e:#}");
            self.say(chat, "The pairing could not be saved. Try again, or look at KAgent's log.").await;
            return true;
        }
        tracing::info!("telegram: paired");
        self.audit(serde_json::json!({"event": "paired", "senderId": from.id, "chatId": chat}));
        self.say(chat, &format!("Paired. This chat now talks to KAgent.\n\n{}", super::HELP)).await;
        true
    }
}
