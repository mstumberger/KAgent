//! The buttons of the cards the bot sent (bots.md sections 4 and 5, 10): Allow once, Deny, Confirm and Ack. A press is
//! honoured only through a token the bot minted for that message (`buttons.rs`). Part of `Bot`.

use std::sync::Arc;

use kagent_core::permission::ApprovalDecision;

use super::Bot;
use crate::bots::buttons::Action;
use crate::bots::cards;
use crate::bots::telegram_api::{CallbackQuery, Markup};

/// What a refused press is told: the same for every reason, so that nothing is learned from it.
const EXPIRED: &str = "This button has expired.";

impl Bot {
    /// A button of the bot was pressed by the owner (the owner check ran before).
    pub(super) async fn press(self: &Arc<Self>, query: &CallbackQuery) {
        let Some(message) = &query.message else { return };
        let chat = message.chat.id;
        let taken = match query.data.as_deref() {
            Some(data) => self.inner.lock().unwrap().buttons.take(data, chat, message.message_id, self.clock.now()),
            None => Err(crate::bots::buttons::Refusal::Unknown),
        };
        let answer = match taken {
            Ok(Action::Approval { request, allow }) => self.approve(chat, message.message_id, &request, allow).await,
            Ok(Action::Ack { alert }) => self.ack(chat, message.message_id, &alert).await,
            Ok(Action::Menu(what)) => self.menu_press(chat, message.message_id, what).await,
            Ok(Action::Run(what)) => self.run_press(chat, message.message_id, what).await,
            Ok(Action::Market(what)) => self.market_press(chat, what).await,
            Err(why) => {
                tracing::info!(?why, "telegram: a button press that stands for nothing is dropped");
                EXPIRED.to_string()
            }
        };
        if let Err(e) = self.api().answer_callback(&query.id, Some(answer.as_str()).filter(|a| !a.is_empty())).await {
            tracing::warn!("telegram: a button press could not be answered: {e}");
        }
    }

    /// Allow once (Confirm), or Deny (Cancel), on a card this bot forwarded: only those can be answered from here.
    async fn approve(&self, chat: i64, message: i64, request: &str, allow: bool) -> String {
        let Some(card) = self.inner.lock().unwrap().cards.remove(request) else {
            // Answered before, on the desktop or by an earlier press.
            return "Already resolved".to_string();
        };
        let decision = if allow { ApprovalDecision::AllowOnce } else { ApprovalDecision::Deny { reason: Some("denied from Telegram".into()) } };
        let (outcome, answer) = match self.agent.resolve(request, decision) {
            true if allow => ("\n\nAllowed once from Telegram.", "Allowed once"),
            true => ("\n\nDenied from Telegram.", "Denied"),
            // The card was answered elsewhere a moment ago, or it timed out.
            false => ("\n\nAlready resolved.", "Already resolved"),
        };
        if let Err(e) = self.api().edit_message_text(chat, message, &format!("{}{outcome}", card.text), Markup::None, None).await {
            tracing::warn!("telegram: the card could not show its outcome: {e}");
        }
        self.audit(serde_json::json!({"event": "approval", "request": request, "answer": answer}));
        tracing::info!(message, "telegram: a card was {answer} from the phone");
        answer.to_string()
    }

    /// "Details" and "Mute this for 4 h" under a market alert (markets.md section 8). The alert stays; its buttons are used up as every card's.
    async fn market_press(&self, chat: i64, what: crate::bots::buttons::MarketPress) -> String {
        use crate::bots::buttons::MarketPress;
        let Some(port) = self.markets.get() else { return "Market watch is not running.".to_string() };
        match what {
            MarketPress::Details(id) => match port.details(&id) {
                Some(text) => {
                    self.say(chat, &text).await;
                    "Details sent".to_string()
                }
                None => "That event is gone.".to_string(),
            },
            MarketPress::Mute(id) => match port.mute(&id, 4) {
                Some(text) => {
                    self.say(chat, &text).await;
                    "Muted for 4 hours".to_string()
                }
                None => "That event is gone.".to_string(),
            },
        }
    }

    async fn ack(&self, chat: i64, message: i64, alert: &str) -> String {
        let key = cards::ack_key(alert);
        let Some(card) = self.inner.lock().unwrap().cards.remove(&key) else {
            return "That alert is gone.".to_string();
        };
        if !self.agent.ack_alert(alert) {
            return "That alert is gone.".to_string();
        }
        if let Err(e) = self.api().edit_message_text(chat, message, &format!("{}\n\nAcknowledged from Telegram.", card.text), Markup::None, None).await {
            tracing::warn!("telegram: the alert could not show it was acknowledged: {e}");
        }
        "Acknowledged".to_string()
    }
}
