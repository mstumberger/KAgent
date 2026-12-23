//! The wait of one card nobody answered (bots.md section 4.1): `ToChat::unanswered`. The kinds, the lines, the hour's budget and the told
//! list are in `unanswered.rs`.

use std::time::Duration;

use kagent_core::permission::ApprovalRequest;
use tokio_util::sync::CancellationToken;

use super::cards;
use super::forward::ToChat;
use super::settings::TelegramSection;
use super::unanswered::{Source, Submit, Take, Waiting};

/// What the wait of a card keeps of it: three ids and two flags, never the card (its input and preview can be large and the wait can be a day).
#[derive(Debug, Clone)]
pub struct Early {
    request_id: String,
    session_id: String,
    /// The card carries an outside agent's ask.
    outside: bool,
    /// The card may go to the chat with its buttons when `allowPrivileged` is on (`cards::forward_rule` for everything but that).
    rule_ok: bool,
    privileged: bool,
}

impl Early {
    pub fn of(card: &ApprovalRequest) -> Self {
        Self {
            request_id: card.request_id.clone(),
            session_id: card.session_id.clone(),
            outside: card.agent.is_some(),
            rule_ok: cards::forward_rule(card, true).is_ok(),
            privileged: card.privileged,
        }
    }
}

impl ToChat {
    /// One card: wait the limit (or until it is answered), look again, and queue its line (bots.md section 4.1).
    pub(super) async fn unanswered(&self, early: Early, cancel: CancellationToken) {
        self.wait_and_tell(&early, &cancel).await;
        self.bots.unanswered.done(&early.request_id);
    }

    async fn wait_and_tell(&self, early: &Early, cancel: &CancellationToken) {
        let section = self.bots.section();
        if !self.on(&section) || self.bots.bot.is_working(&early.session_id) {
            return;
        }
        let minutes = section.unanswered_after_min;
        tokio::select! {
            () = cancel.cancelled() => return,
            () = self.bots.clock.sleep(Duration::from_secs(u64::from(minutes) * 60)) => {}
        }
        // Everything is asked again: the owner may have answered, switched the line off or unpaired meanwhile.
        let section = self.bots.section();
        if !self.on(&section) || self.bots.bot.is_working(&early.session_id) {
            return;
        }
        if !self.bots.agent.pending().iter().any(|p| p.request_id == early.request_id) {
            return;
        }
        let ruled = self.bots.agent.withheld(&early.session_id).await;
        // A card the chat has had since the forward delay (with its buttons, or the sentence of the window) needs no second line.
        let goes = section.forward_approvals && early.rule_ok && (!early.privileged || section.allow_privileged);
        if section.forward_approvals && u64::from(section.approval_forward_sec) <= u64::from(minutes) * 60 && (ruled || goes) {
            return;
        }
        let source = if early.outside { Source::OutsideAgent } else { self.bots.agent.source_of(&early.session_id).await };
        let waiting = Waiting { id: early.request_id.clone(), source, minutes, ruled };
        if let Submit::Queued { gather: true, wait } = self.bots.unanswered.submit(waiting, self.bots.clock.now()) {
            self.gather(wait).await;
        }
    }

    /// The end of a gathering: its messages, or a wait for the hour's budget (nothing is dropped, nothing queues without bound).
    async fn gather(&self, mut wait: Duration) {
        loop {
            self.bots.clock.sleep(wait).await;
            let Some(pairing) = self.bots.served() else {
                self.bots.unanswered.discard();
                return;
            };
            match self.bots.unanswered.take(self.bots.clock.now()) {
                Take::Wait(again) => wait = again,
                Take::Send(texts) => {
                    tracing::info!(messages = texts.len(), "telegram: cards nobody answered are announced");
                    for text in texts {
                        self.bots.bot.say(pairing.chat_id, &text).await;
                    }
                    return;
                }
            }
        }
    }

    fn on(&self, section: &TelegramSection) -> bool {
        section.notify_unanswered && self.bots.served().is_some()
    }
}
