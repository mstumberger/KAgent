//! The one layer everything sent to Telegram passes (bots.md section 10, "What leaves the machine"): the daemon's
//! redactor and the bot token are taken out of the text, a text that is too long is cut, and a chat that is not the
//! paired one is refused. Reads (`getUpdates`, `getFile`, ...) and answers to buttons go through unchanged.

use std::sync::Arc;

use async_trait::async_trait;

use super::telegram_api::{ApiError, Keyboard, Markup, Message, RemoteFile, TelegramApi, Update, User};
use kagent_core::util::truncate_str;

/// Telegram takes 4096 characters; what the bot composes is split before this, so this only catches the rest.
pub const MAX_TEXT: usize = 4096;
const CUT_NOTE: &str = "\n[cut: the rest is in KAgent]";

/// What takes secrets out of a text.
pub type Redact = Arc<dyn Fn(&str) -> String + Send + Sync>;

pub struct Outgoing {
    pub inner: Arc<dyn TelegramApi>,
    /// The paired chat now; nothing else may be written to.
    pub owner_chat: Option<i64>,
    pub redact: Redact,
}

/// `[redacted]` for every secret, and the text cut to what Telegram takes. A cut text is plain: a tag may have been in it.
pub fn clean(redact: &Redact, text: &str, markup: Markup) -> (String, Markup) {
    let text = redact(text);
    if text.chars().count() <= MAX_TEXT {
        return (text, markup);
    }
    let room = MAX_TEXT - CUT_NOTE.chars().count();
    let cut: String = text.chars().take(room).collect();
    (format!("{cut}{CUT_NOTE}"), Markup::None)
}

impl Outgoing {
    fn allowed(&self, chat: i64) -> Result<(), ApiError> {
        if self.owner_chat == Some(chat) {
            Ok(())
        } else {
            Err(ApiError::Transport("not sent: that chat is not the paired one".into()))
        }
    }
}

#[async_trait]
impl TelegramApi for Outgoing {
    async fn get_me(&self) -> Result<User, ApiError> {
        self.inner.get_me().await
    }

    async fn get_updates(&self, offset: Option<i64>, timeout_sec: u32) -> Result<Vec<Update>, ApiError> {
        self.inner.get_updates(offset, timeout_sec).await
    }

    async fn send_message(&self, chat_id: i64, text: &str, markup: Markup, keyboard: Option<Keyboard>) -> Result<Message, ApiError> {
        self.allowed(chat_id)?;
        let (text, markup) = clean(&self.redact, text, markup);
        self.inner.send_message(chat_id, &text, markup, keyboard).await
    }

    async fn edit_message_text(&self, chat_id: i64, message_id: i64, text: &str, markup: Markup, keyboard: Option<Keyboard>) -> Result<Message, ApiError> {
        self.allowed(chat_id)?;
        let (text, markup) = clean(&self.redact, text, markup);
        self.inner.edit_message_text(chat_id, message_id, &text, markup, keyboard).await
    }

    async fn answer_callback(&self, callback_id: &str, text: Option<&str>) -> Result<bool, ApiError> {
        let text = text.map(|t| truncate_str(&(self.redact)(t), 200).to_string());
        self.inner.answer_callback(callback_id, text.as_deref()).await
    }

    async fn get_file(&self, file_id: &str) -> Result<RemoteFile, ApiError> {
        self.inner.get_file(file_id).await
    }

    async fn download(&self, path: &str) -> Result<Vec<u8>, ApiError> {
        self.inner.download(path).await
    }

    async fn leave_chat(&self, chat_id: i64) -> Result<bool, ApiError> {
        self.inner.leave_chat(chat_id).await
    }

    async fn pin_chat_message(&self, chat_id: i64, message_id: i64) -> Result<bool, ApiError> {
        self.allowed(chat_id)?;
        self.inner.pin_chat_message(chat_id, message_id).await
    }

    async fn unpin_chat_message(&self, chat_id: i64, message_id: i64) -> Result<bool, ApiError> {
        self.allowed(chat_id)?;
        self.inner.unpin_chat_message(chat_id, message_id).await
    }

    async fn send_voice(&self, chat_id: i64, audio: Vec<u8>, mime: &str) -> Result<Message, ApiError> {
        self.allowed(chat_id)?;
        self.inner.send_voice(chat_id, audio, mime).await
    }

    async fn send_file(&self, chat_id: i64, field: &str, name: &str, mime: &str, bytes: Vec<u8>) -> Result<Message, ApiError> {
        self.allowed(chat_id)?;
        self.inner.send_file(chat_id, field, name, mime, bytes).await
    }

    async fn set_my_commands(&self, chat_id: i64, commands: &[(&str, &str)]) -> Result<bool, ApiError> {
        self.allowed(chat_id)?;
        self.inner.set_my_commands(chat_id, commands).await
    }
}
