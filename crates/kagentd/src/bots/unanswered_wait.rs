//! The wait of one card nobody answered (bots.md section 4.1): `ToChat::unanswered`. The kinds, the lines and the told list are in `unanswered.rs`.

use std::time::Duration;

use kagent_core::permission::ApprovalRequest;

use super::forward::ToChat;
use super::settings::TelegramSection;
use super::unanswered::{compose, Source, Submit, Waiting, GATHER};

impl ToChat {
    /// One card: wait the limit, look again, and queue its line (bots.md section 4.1).
    pub(super) async fn unanswered(&self, card: ApprovalRequest) {
        let section = self.bots.section();
        if !self.on(&section) || self.bots.bot.is_working(&card.session_id) {
            return;
        }
        let minutes = section.unanswered_after_min;
        self.bots.clock.sleep(Duration::from_secs(u64::from(minutes) * 60)).await;
        // Everything is asked again: the owner may have answered, switched the line off or unpaired meanwhile.
        let section = self.bots.section();
        if !self.on(&section) || self.bots.bot.is_working(&card.session_id) {
            return;
        }
        if !self.bots.agent.pending().iter().any(|p| p.request_id == card.request_id) {
            return;
        }
        let ruled = self.bots.agent.withheld(&card.session_id).await;
        // A card the chat has had since the forward delay (with its buttons, or the sentence of the window) needs no second line.
        let forwarded = section.forward_approvals && u64::from(section.approval_forward_sec) <= u64::from(minutes) * 60 && (ruled || self.goes(&card));
        if forwarded {
            return;
        }
        let source = if card.agent.is_some() { Source::OutsideAgent } else { self.bots.agent.source_of(&card.session_id).await };
        match self.bots.unanswered.submit(Waiting { id: card.request_id.clone(), source, minutes, ruled }) {
            Submit::Duplicate | Submit::Queued { gather: false } => {}
            Submit::Queued { gather: true } => {
                self.bots.clock.sleep(GATHER).await;
                let batch = self.bots.unanswered.take();
                let Some(pairing) = self.bots.served() else { return };
                tracing::info!(cards = batch.len(), "telegram: cards nobody answered are announced");
                for text in compose(&batch) {
                    self.bots.bot.say(pairing.chat_id, &text).await;
                }
            }
        }
    }

    fn on(&self, section: &TelegramSection) -> bool {
        section.notify_unanswered && self.bots.served().is_some()
    }
}
