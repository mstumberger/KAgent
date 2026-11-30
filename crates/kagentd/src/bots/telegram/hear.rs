//! A clip of the owner's words (bots.md section 3.1): a voice note, an audio file or an audio document. Part of `Bot`.

use std::sync::Arc;

use super::Bot;
use crate::bots::telegram_api::{safe_file_path, Clip, Markup, MAX_FILE_BYTES};
use crate::bots::voice_io::{self, Heard};

/// The longest clip taken, in seconds (bots.md section 3.1).
pub const MAX_VOICE_SECS: i64 = 300;

impl Bot {
    /// The owner-only check has passed. Caps first, then the format, then the speech-to-text provider of the settings (a voice note may
    /// still go to the Gemini chat model of S29, else one line says where to set one); nothing is downloaded before all of that.
    /// What was heard is shown as `heard: ...` and handled as the owner's text message. A language that is not Slovenian or English,
    /// an empty or doubtful transcript start no turn.
    pub(super) async fn voice(self: &Arc<Self>, chat: i64, clip: &Clip) {
        let what = if clip.note { "voice note" } else { "audio file" };
        if clip.size.is_some_and(|n| n > MAX_FILE_BYTES as i64) {
            return self.say(chat, &format!("That {what} is over 20 MB, which is more than Telegram lets a bot download. Send a shorter one, or type it.")).await;
        }
        if clip.duration > MAX_VOICE_SECS {
            return self.say(chat, &format!("That {what} is longer than {} minutes. Send a shorter one, or type it.", MAX_VOICE_SECS / 60)).await;
        }
        let mime = match voice_io::audio_mime(clip.mime.as_deref(), clip.file_name.as_deref(), clip.note) {
            Ok(mime) => mime,
            Err(format) => return self.say(chat, &format!("That audio is in {format}, which the speech-to-text providers do not take. Send it as Ogg, MP3, M4A, FLAC or WAV, or type instead.")).await,
        };
        let io = self.agent.voice_io();
        let gemini = if io.stt_set() || !clip.note || mime != "audio/ogg" { None } else { self.agent.transcriber() };
        if !io.stt_set() && gemini.is_none() {
            return self.say(chat, voice_io::none_set_line()).await;
        }
        let bytes = async {
            let file = self.api().get_file(&clip.file_id).await.map_err(|e| e.to_string())?;
            let path = file.file_path.as_deref().and_then(safe_file_path).ok_or("Telegram gave no plain file path")?;
            self.api().download(path).await.map_err(|e| e.to_string())
        }
        .await;
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(why) => {
                tracing::warn!("telegram: a clip was not downloaded: {why}");
                return self.say(chat, &format!("The {what} could not be downloaded. Try again, or type instead.")).await;
            }
        };
        let heard: Result<Heard, String> = match gemini {
            Some(transcriber) => match transcriber.transcribe(bytes).await {
                Ok(text) => Ok(Heard { text, language: None, low_confidence: false }),
                Err(e) => {
                    tracing::warn!("telegram: a voice note was not transcribed: {e:#}");
                    Err("The voice note could not be transcribed. Try again, or type instead.".to_string())
                }
            },
            None => io.hear(bytes, mime, clip.duration as f64).await,
        };
        match heard {
            Err(why) => self.say(chat, &why).await,
            Ok(h) if h.text.trim().is_empty() || h.low_confidence => self.say(chat, "The voice note said nothing I could hear. Try again, or type instead.").await,
            Ok(h) if !voice_io::is_owners_language(h.language.as_deref()) => self.say(chat, "I did not catch that.").await,
            Ok(h) => {
                let words = h.text.trim();
                // What was heard, as it was heard, before the answer: a mis-hearing is visible.
                let echo = format!("<i>heard: {}</i>", words.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"));
                if let Err(e) = self.api().send_message(chat, &echo, Markup::Html, None).await {
                    tracing::warn!("telegram: the transcript was not echoed: {e}");
                }
                self.turn_from(chat, words, Vec::new(), true).await
            }
        }
    }
}
