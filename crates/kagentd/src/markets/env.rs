//! What market watch needs of the daemon to tell the owner (markets.md section 8): the Telegram chat, the desktop, a voice, and the Brain's
//! provider. The real one is here; the tests have a fake that records what was asked.

use std::sync::Arc;

use async_trait::async_trait;

use crate::bots::buttons::{Action, MarketPress};
use crate::bots::Bots;
use crate::notify::{Channel, Notification, Notifier, Urgency};

#[async_trait]
pub trait Env: Send + Sync {
    /// An alert in the paired chat with the buttons "Details" and "Mute this for 4 h". False when the chat cannot be reached.
    async fn telegram_event(&self, id: &str, text: &str) -> bool;
    /// A plain message in the paired chat.
    async fn telegram_text(&self, text: &str) -> bool;
    async fn desktop(&self, title: &str, body: &str);
    /// Says `text` aloud; false when nothing can speak.
    async fn say(&self, text: &str) -> bool;
    /// The name of the Brain's provider when the Brain is a cloud model.
    fn brain_cloud(&self) -> Option<String>;
}

pub struct RealEnv {
    pub bots: Arc<Bots>,
    pub notifier: Arc<Notifier>,
    pub speech: Arc<crate::speech::Speech>,
    pub providers: Arc<kagent_providers::ProviderStore>,
    pub settings: Arc<std::sync::RwLock<crate::settings::Settings>>,
}

#[async_trait]
impl Env for RealEnv {
    async fn telegram_event(&self, id: &str, text: &str) -> bool {
        let Some(pairing) = self.bots.served() else { return false };
        let rows = vec![vec![("Details".to_string(), Action::Market(MarketPress::Details(id.to_string()))), ("Mute this for 4 h".to_string(), Action::Market(MarketPress::Mute(id.to_string())))]];
        match self.bots.bot.card(pairing.chat_id, &format!("market:{id}"), text, rows).await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("markets: an alert was not sent to Telegram: {e}");
                false
            }
        }
    }

    async fn telegram_text(&self, text: &str) -> bool {
        let Some(pairing) = self.bots.served() else { return false };
        self.bots.bot.say(pairing.chat_id, text).await;
        true
    }

    async fn desktop(&self, title: &str, body: &str) {
        let _ = self.notifier.send(Notification { title: title.into(), body: body.into(), urgency: Urgency::Normal, channels: vec![Channel::Desktop] }).await;
    }

    async fn say(&self, text: &str) -> bool {
        if crate::screen_watch::say::speak("", text) {
            return true;
        }
        match self.speech.speak(text, kagent_providers::voice::AudioFormat::Pcm).await {
            Ok(audio) => crate::tracker::env::play(&audio.bytes, audio.rate).await,
            Err(_) => false,
        }
    }

    fn brain_cloud(&self) -> Option<String> {
        let chat = self.settings.read().unwrap().chat_model.clone();
        let r = self.providers.resolve(&chat).ok()?;
        (!kagent_providers::is_local_url(&r.provider.api.base_url)).then(|| r.provider.name.clone())
    }
}
