//! What the bot needs of speech (bots.md section 3.1): hear a voice note, say an answer as one. The daemon's `DaemonVoice` goes through
//! `Speech` (the providers of voice-providers.md); the tests use a fake. A voice note is Ogg with Opus, which the speech-to-text
//! providers take as it is, and the voice reply is `opus` (Ogg) or `mp3`, which `sendVoice` takes as they are: nothing is converted.

use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use kagent_providers::voice::AudioFormat;

use crate::settings::Settings;
use crate::speech::Speech;

/// What a voice note said.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub text: String,
    /// `sl`, `en`, or what the provider called it; `None` when it did not say.
    pub language: Option<String>,
    pub low_confidence: bool,
}

/// A voice reply: the file and its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceFile {
    pub bytes: Vec<u8>,
    /// `audio/ogg` or `audio/mpeg`.
    pub mime: &'static str,
}

#[async_trait]
pub trait VoiceIo: Send + Sync {
    /// A speech-to-text provider is set (voice-providers.md section 4).
    fn stt_set(&self) -> bool;
    /// A text-to-speech provider is set.
    fn tts_set(&self) -> bool;
    /// The words of a voice note of `seconds` (Ogg with Opus); the error is a sentence for the owner.
    async fn hear(&self, ogg: Vec<u8>, seconds: f64) -> Result<Heard, String>;
    /// `text` as a voice note; the error is a sentence for the owner.
    async fn say(&self, text: &str) -> Result<VoiceFile, String>;
}

/// No speech at all: the tests of a bot with no provider, and the default of a fake agent.
pub struct NoVoice;

#[async_trait]
impl VoiceIo for NoVoice {
    fn stt_set(&self) -> bool {
        false
    }
    fn tts_set(&self) -> bool {
        false
    }
    async fn hear(&self, _ogg: Vec<u8>, _seconds: f64) -> Result<Heard, String> {
        Err(crate::speech::SET_STT.to_string())
    }
    async fn say(&self, _text: &str) -> Result<VoiceFile, String> {
        Err(crate::speech::SET_TTS.to_string())
    }
}

/// The daemon's speech providers.
pub struct DaemonVoice {
    pub speech: Arc<Speech>,
    pub settings: Arc<RwLock<Settings>>,
}

#[async_trait]
impl VoiceIo for DaemonVoice {
    fn stt_set(&self) -> bool {
        !self.settings.read().unwrap().voice_config().stt_provider.is_empty()
    }

    fn tts_set(&self) -> bool {
        !self.settings.read().unwrap().voice_config().tts_provider.is_empty()
    }

    async fn hear(&self, ogg: Vec<u8>, seconds: f64) -> Result<Heard, String> {
        // The language is not forced: the owner speaks Slovenian and English, and the provider says which it heard.
        let t = self.speech.transcribe(ogg, "audio/ogg", None, Some(seconds)).await.map_err(|e| e.plain())?;
        Ok(Heard { text: t.text, language: t.language, low_confidence: t.low_confidence })
    }

    async fn say(&self, text: &str) -> Result<VoiceFile, String> {
        // Ogg with Opus first; a server that cannot make it is asked for MP3, which `sendVoice` takes too.
        match self.speech.speak(text, AudioFormat::Opus).await {
            Ok(a) => Ok(VoiceFile { bytes: a.bytes, mime: "audio/ogg" }),
            Err(opus) => match self.speech.speak(text, AudioFormat::Mp3).await {
                Ok(a) => Ok(VoiceFile { bytes: a.bytes, mime: "audio/mpeg" }),
                Err(_) => Err(opus.plain()),
            },
        }
    }
}

/// Whether a language the provider named is one the owner speaks (Slovenian or English), or none was named.
pub fn is_owners_language(language: Option<&str>) -> bool {
    language.is_none_or(|l| matches!(l, "sl" | "en"))
}

/// Which providers a voice note needs, for the line that says where to set them.
pub fn none_set_line() -> &'static str {
    "Voice notes need a speech-to-text provider: Settings -> Voice (Speech)."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_slovenian_and_english_are_the_owners() {
        assert!(is_owners_language(Some("sl")) && is_owners_language(Some("en")) && is_owners_language(None));
        assert!(!is_owners_language(Some("german")) && !is_owners_language(Some("hi")));
    }
}
