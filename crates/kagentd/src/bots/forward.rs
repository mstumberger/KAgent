//! What goes to the chat by itself (bots.md sections 4 and 5): the Telegram channel of
//! the `Notifier` (reminders and results of automations), raised alerts, and approval
//! cards that waited their delay. Nothing is sent while the bot is off, has no token or
//! no paired chat (`Bots::served`), whoever asks.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::permission::ApprovalRequest;
use kagent_core::protocol::AgentEvent;
use tokio::sync::broadcast;

use super::cards;
use super::buttons::Action;
use super::telegram::Follow;
use super::Bots;
use crate::notify::{Notification, TelegramSink};
use crate::watch::{Alert, AlertPush};

/// The Telegram sink of the daemon: one per `Bots`, registered in `Bots::start`.
pub struct ToChat {
    pub bots: Arc<Bots>,
}

#[async_trait]
impl TelegramSink for ToChat {
    async fn notify(&self, notification: Notification) {
        let Some(pairing) = self.bots.served() else {
            return tracing::debug!("telegram: the bot is off, a notification is not sent");
        };
        self.bots.bot.say(pairing.chat_id, &format!("{}\n{}", notification.title, notification.body)).await;
    }
}

impl AlertPush for ToChat {
    /// Called where the alert is raised (under no lock of the manager): the message is sent in a task.
    fn raised(&self, alert: &Alert) {
        if let Some(chat) = self.bots.alert_goes(alert) {
            let (bots, alert) = (self.bots.clone(), alert.clone());
            tokio::spawn(async move {
                let rows = vec![vec![("Ack".to_string(), Action::Ack { alert: alert.id.clone() })]];
                if let Err(e) = bots.bot.card(chat, &cards::ack_key(&alert.id), &cards::alert_text(&alert), rows).await {
                    tracing::warn!("telegram: an alert was not pushed: {e}");
                }
            });
        }
    }
}

impl ToChat {
    /// The events of the daemon: a card that waits long enough goes to the chat, and a
    /// resolved card is forgotten.
    pub async fn watch_cards(self: Arc<Self>) {
        let mut events = self.bots.events.subscribe();
        loop {
            match events.recv().await {
                Ok(AgentEvent::ApprovalRequested(card)) => {
                    let me = self.clone();
                    if self.bots.section().notify_unanswered {
                        let (again, early, cancel) = (self.clone(), super::unanswered_wait::Early::of(&card), self.bots.unanswered.watch(&card.request_id));
                        tokio::spawn(async move { again.unanswered(early, cancel).await });
                    }
                    tokio::spawn(async move { me.approval(card).await });
                }
                Ok(AgentEvent::ApprovalResolved { request_id, .. }) => {
                    self.bots.unanswered.resolved(&request_id);
                    self.bots.bot.card_gone(&request_id);
                }
                Ok(AgentEvent::RunUpdated { run_id, .. }) => {
                    if self.bots.served().is_some() {
                        let (bot, follow) = (self.bots.bot.clone(), Follow::IfSettingSays(self.bots.section().notify_runs));
                        tokio::spawn(async move { bot.run_changed(&run_id, follow).await });
                    }
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    }

    /// A card goes to the chat: at once when the owner's Telegram message caused the call (bots.md section 4), else after
    /// `approvalForwardSec` while it still waits.
    async fn approval(&self, card: ApprovalRequest) {
        if self.bots.served().is_none() {
            return;
        }
        if self.bots.bot.is_working(&card.session_id) {
            return self.asked_here(card).await;
        }
        let delay = self.bots.section().approval_forward_sec;
        let withheld = self.bots.agent.withheld(&card.session_id).await;
        if !self.goes(&card) {
            return;
        }
        self.bots.clock.sleep(Duration::from_secs(u64::from(delay))).await;
        // Answered on the desktop meanwhile, or the owner switched things off: nothing is sent.
        if !self.goes(&card) || !self.bots.agent.pending().iter().any(|pending| pending.request_id == card.request_id) {
            return;
        }
        if withheld {
            return self.in_window().await;
        }
        self.send_card(&card).await;
    }

    /// The call was caused by a message of the owner on Telegram: he is asked there, with what will happen. A card that may
    /// not go to the phone is announced, so the turn does not wait in silence.
    async fn asked_here(&self, card: ApprovalRequest) {
        let Some(pairing) = self.bots.served() else { return };
        if self.bots.agent.withheld(&card.session_id).await {
            return self.in_window().await;
        }
        if let Err(why) = cards::ask_here_rule(&card, self.bots.section().allow_privileged) {
            tracing::info!(tool = %card.tool, "telegram: {why}");
            self.bots.bot.say(pairing.chat_id, &format!("This needs your approval on the desktop: {}", card.summary)).await;
            return;
        }
        self.send_card(&card).await;
    }

    /// A card of a ruled conversation: the chat is told only that one waits in the window (routes.md section 12.12.5).
    async fn in_window(&self) {
        let Some(pairing) = self.bots.served() else { return };
        tracing::info!("telegram: a card of a ruled project stays in the window");
        self.bots.bot.say(pairing.chat_id, super::agent::CARD_IN_WINDOW).await;
    }

    async fn send_card(&self, card: &ApprovalRequest) {
        let Some(pairing) = self.bots.served() else { return };
        let (yes, no) = cards::labels(card);
        let rows = vec![vec![
            (yes.to_string(), Action::Approval { request: card.request_id.clone(), allow: true }),
            (no.to_string(), Action::Approval { request: card.request_id.clone(), allow: false }),
        ]];
        tracing::info!(tool = %card.tool, "telegram: an approval card is forwarded");
        if let Err(e) = self.bots.bot.card(pairing.chat_id, &card.request_id, &cards::approval_text(card), rows).await {
            tracing::warn!("telegram: an approval card was not forwarded: {e}");
        }
    }

    /// Whether the card may go to the chat now: forwarding is on, the bot serves a chat,
    /// and the rule of bots.md section 4 allows this card. "Always" is never offered, so
    /// there is no third button to leave out.
    pub(super) fn goes(&self, card: &ApprovalRequest) -> bool {
        let section = self.bots.section();
        section.forward_approvals && self.bots.served().is_some() && matches!(cards::forward_rule(card, section.allow_privileged), Ok(()))
    }
}
