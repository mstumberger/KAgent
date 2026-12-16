//! The JSON of the Bot API as KAgent reads it (bots.md section 3): the types below mirror it, so they keep its
//! snake_case names, and a field a type does not name is simply ignored (or, for `Message` and `Update`, collected,
//! so that the owner check of bots.md section 10 can look at any update type).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::MAX_FILE_BYTES;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct User {
    pub id: i64,
    pub is_bot: bool,
    pub first_name: String,
    pub username: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct Chat {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub username: Option<String>,
    pub first_name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct Voice {
    pub file_id: String,
    pub duration: i64,
    pub mime_type: Option<String>,
    pub file_size: Option<i64>,
}

/// An audio file (`sendAudio`'s kind, and what a phone's player shares): not a voice note, but a clip of words too (bots.md section 3.1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct Audio {
    pub file_id: String,
    pub duration: i64,
    pub mime_type: Option<String>,
    pub file_name: Option<String>,
    pub file_size: Option<i64>,
}

/// What the bot hears: a voice note, an audio file, or a document of an audio type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clip {
    pub file_id: String,
    /// Seconds; 0 when the update does not say (a document).
    pub duration: i64,
    pub mime: Option<String>,
    pub file_name: Option<String>,
    pub size: Option<i64>,
    /// A voice note (Ogg with Opus), not a file.
    pub note: bool,
}

/// One size of a photo: Telegram sends the same picture in several, smallest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct PhotoSize {
    pub file_id: String,
    pub width: i64,
    pub height: i64,
    pub file_size: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct Message {
    pub message_id: i64,
    pub from: Option<User>,
    pub chat: Chat,
    pub date: i64,
    pub text: Option<String>,
    pub voice: Option<Voice>,
    pub audio: Option<Audio>,
    /// A photo (vision.md section 2): its sizes, and the words sent with it.
    pub photo: Vec<PhotoSize>,
    pub caption: Option<String>,
    /// A message sent through another bot (inline mode): never the owner's words (bots.md section 10).
    pub via_bot: Option<User>,
    /// Set on a message that was forwarded; the old names are kept for the Bot API versions that still send them.
    pub forward_origin: Option<Value>,
    pub forward_from: Option<Value>,
    pub forward_from_chat: Option<Value>,
    pub forward_date: Option<i64>,
    /// The message this one answers (a reply to a question of a run).
    pub reply_to_message: Option<Box<Message>>,
    /// Every other field of the message: a photo, a document, a sticker, ... is here.
    #[serde(flatten)]
    pub other: serde_json::Map<String, Value>,
}

impl Message {
    /// The service message Telegram makes when a message is pinned (`pinned_message`): no words of anybody.
    pub fn is_pin_notice(&self) -> bool {
        self.other.contains_key("pinned_message")
    }

    /// The biggest size of the photo that Telegram lets a bot download.
    pub fn best_photo(&self) -> Option<&PhotoSize> {
        self.photo.iter().filter(|p| p.file_size.is_none_or(|n| n as usize <= MAX_FILE_BYTES)).max_by_key(|p| p.width * p.height)
    }

    /// A message the owner forwarded: content, never an instruction (bots.md section 10).
    pub fn is_forwarded(&self) -> bool {
        self.forward_origin.is_some() || self.forward_from.is_some() || self.forward_from_chat.is_some() || self.forward_date.is_some()
    }

    /// A photo, a document, ...: anything but text and a clip.
    pub fn is_attachment(&self) -> bool {
        !self.other.is_empty() && self.document_clip().is_none()
    }

    /// The voice note, the audio file or the audio document of the message (bots.md section 3.1).
    pub fn clip(&self) -> Option<Clip> {
        if let Some(v) = &self.voice {
            return Some(Clip { file_id: v.file_id.clone(), duration: v.duration, mime: v.mime_type.clone(), file_name: None, size: v.file_size, note: true });
        }
        if let Some(a) = &self.audio {
            return Some(Clip { file_id: a.file_id.clone(), duration: a.duration, mime: a.mime_type.clone(), file_name: a.file_name.clone(), size: a.file_size, note: false });
        }
        self.document_clip()
    }

    /// A document whose type says it is audio.
    fn document_clip(&self) -> Option<Clip> {
        let d = self.other.get("document")?.as_object()?;
        let text = |k: &str| d.get(k).and_then(Value::as_str).map(str::to_string);
        let mime = text("mime_type").filter(|m| m.starts_with("audio/"))?;
        Some(Clip { file_id: text("file_id")?, duration: 0, mime: Some(mime), file_name: text("file_name"), size: d.get("file_size").and_then(Value::as_i64), note: false })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct CallbackQuery {
    pub id: String,
    pub from: Option<User>,
    /// The message that carries the button.
    pub message: Option<Message>,
    pub data: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct Update {
    pub update_id: i64,
    pub message: Option<Message>,
    pub edited_message: Option<Message>,
    pub callback_query: Option<CallbackQuery>,
    /// The bot was added to a chat, or removed from one.
    pub my_chat_member: Option<ChatMemberUpdated>,
    /// Every other type (an inline query, a channel post, a poll, ...): kept so that its sender and chat can be read.
    #[serde(flatten)]
    pub other: serde_json::Map<String, Value>,
}

/// `my_chat_member`: what happened to the bot in a chat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct ChatMemberUpdated {
    pub chat: Chat,
    pub from: Option<User>,
}

/// What `getFile` answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct RemoteFile {
    pub file_id: String,
    pub file_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct Parameters {
    #[serde(default)]
    pub(super) retry_after: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Answer<T> {
    pub(super) ok: bool,
    pub(super) result: Option<T>,
    pub(super) description: Option<String>,
    pub(super) parameters: Option<Parameters>,
}

