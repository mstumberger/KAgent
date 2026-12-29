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
    /// The words of a clip of `seconds` and type `mime` (one of `audio_mime`'s); the error is a sentence for the owner.
    async fn hear(&self, audio: Vec<u8>, mime: &str, seconds: f64) -> Result<Heard, String>;
    /// `text` as a voice note; the error is a sentence for the owner.
    async fn say(&self, text: &str) -> Result<VoiceFile, String>;
}

/// No speech at all: the default of the fake agent of the tests.
#[cfg(test)]
pub struct NoVoice;

#[cfg(test)]
#[async_trait]
impl VoiceIo for NoVoice {
    fn stt_set(&self) -> bool {
        false
    }
    fn tts_set(&self) -> bool {
        false
    }
    async fn hear(&self, _audio: Vec<u8>, _mime: &str, _seconds: f64) -> Result<Heard, String> {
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

    async fn hear(&self, audio: Vec<u8>, mime: &str, seconds: f64) -> Result<Heard, String> {
        // The language is not forced: the owner speaks Slovenian and English, and the provider says which it heard.
        let t = self.speech.transcribe(audio, mime, None, (seconds > 0.0).then_some(seconds)).await.map_err(|e| e.plain())?;
        Ok(Heard { text: t.text, language: t.language, low_confidence: t.low_confidence })
    }

    async fn say(&self, text: &str) -> Result<VoiceFile, String> {
        // Ogg with Opus first; a server that cannot make it is asked for MP3, which `sendVoice` takes too.
        // A provider that makes WAV only (Piper on this machine, local-speech.md section 6) answers PCM: no voice note is made of it.
        const WAV_ONLY: &str = "the text-to-speech provider makes WAV only, and a voice note needs Ogg or MP3";
        match self.speech.speak(text, AudioFormat::Opus).await {
            Ok(a) if a.format == AudioFormat::Pcm => Err(WAV_ONLY.into()),
            Ok(a) => Ok(VoiceFile { bytes: a.bytes, mime: "audio/ogg" }),
            Err(opus) => match self.speech.speak(text, AudioFormat::Mp3).await {
                Ok(a) if a.format == AudioFormat::Pcm => Err(WAV_ONLY.into()),
                Ok(a) => Ok(VoiceFile { bytes: a.bytes, mime: "audio/mpeg" }),
                Err(_) => Err(opus.plain()),
            },
        }
    }
}

/// The type a clip is sent to the provider under, when it is a format every speech-to-text provider takes (Ogg or Opus, MP3, M4A or MP4,
/// FLAC, WAV, WebM); else the name of the format for the owner (bots.md section 3.1). The update's type first, then the file name's ending;
/// a voice note with no type is Ogg. Nothing is converted: no transcoder is used.
pub fn audio_mime(mime: Option<&str>, file_name: Option<&str>, note: bool) -> Result<&'static str, String> {
    let by_type = mime.map(|m| m.split(';').next().unwrap_or("").trim().to_ascii_lowercase()).filter(|m| !m.is_empty());
    let by_name = file_name.and_then(|n| n.rsplit_once('.')).map(|(_, e)| e.to_ascii_lowercase());
    let taken = |key: &str| -> Option<&'static str> {
        Some(match key {
            "audio/ogg" | "audio/opus" | "application/ogg" | "ogg" | "oga" | "opus" => "audio/ogg",
            "audio/mpeg" | "audio/mp3" | "audio/mpga" | "mp3" | "mpga" => "audio/mpeg",
            "audio/mp4" | "audio/m4a" | "audio/x-m4a" | "m4a" | "mp4" => "audio/mp4",
            "audio/flac" | "audio/x-flac" | "flac" => "audio/flac",
            "audio/wav" | "audio/x-wav" | "audio/wave" | "wav" => "audio/wav",
            "audio/webm" | "webm" => "audio/webm",
            _ => return None,
        })
    };
    if let Some(found) = by_type.as_deref().and_then(taken).or_else(|| by_name.as_deref().and_then(taken)) {
        return Ok(found);
    }
    if note && by_type.is_none() {
        return Ok("audio/ogg");
    }
    let named = by_type.map(|m| m.trim_start_matches("audio/").trim_start_matches("x-").to_string()).or(by_name).unwrap_or_default();
    Err(if by_unknown(&named) { "an unknown format".to_string() } else { named.to_ascii_uppercase() })
}

fn by_unknown(named: &str) -> bool {
    named.is_empty() || named == "octet-stream"
}

/// Whether a language the provider named is one the owner speaks (Slovenian or English), or none was named.
pub fn is_owners_language(language: Option<&str>) -> bool {
    language.is_none_or(|l| matches!(l, "sl" | "en"))
}

/// Which providers a voice note needs, for the line that says where to set them.
pub fn none_set_line() -> &'static str {
    "Voice notes need a speech-to-text provider: Settings -> Voice -> Speech."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_slovenian_and_english_are_the_owners() {
        assert!(is_owners_language(Some("sl")) && is_owners_language(Some("en")) && is_owners_language(None));
        assert!(!is_owners_language(Some("german")) && !is_owners_language(Some("hi")));
    }

    #[test]
    fn the_formats_every_provider_takes_and_the_ones_refused_by_name() {
        for (mime, name, note, want) in [
            (Some("audio/ogg"), None, true, "audio/ogg"),
            (None, None, true, "audio/ogg"),
            (Some("audio/opus"), None, false, "audio/ogg"),
            (Some("audio/mpeg"), Some("song.mp3"), false, "audio/mpeg"),
            (Some("audio/x-m4a"), None, false, "audio/mp4"),
            (Some("audio/mp4"), Some("x.m4a"), false, "audio/mp4"),
            (Some("audio/flac"), None, false, "audio/flac"),
            (Some("audio/x-wav"), None, false, "audio/wav"),
            (Some("audio/webm; codecs=opus"), None, false, "audio/webm"),
            (None, Some("note.OGA"), false, "audio/ogg"),
            (Some("application/octet-stream"), Some("a.mp3"), false, "audio/mpeg"),
        ] {
            assert_eq!(audio_mime(mime, name, note), Ok(want), "{mime:?} {name:?}");
        }
        assert_eq!(audio_mime(Some("audio/aac"), Some("a.aac"), false), Err("AAC".to_string()));
        assert_eq!(audio_mime(Some("audio/amr"), None, false), Err("AMR".to_string()));
        assert_eq!(audio_mime(None, Some("a.wma"), false), Err("WMA".to_string()));
        assert_eq!(audio_mime(None, None, false), Err("an unknown format".to_string()));
    }
}
