//! Voice providers (voice-providers.md): speech to text and text to speech behind two traits. `catalog.rs` lists the providers,
//! `openai.rs` is the adapter of the OpenAI-compatible endpoints (OpenAI, Groq, a local server), `multipart.rs` and `wav.rs` the two
//! small formats the requests need. Nothing here reads a setting or a key store: the daemon passes a base address and a key.

pub mod catalog;
pub mod multipart;
pub mod openai;
pub mod wav;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// The most audio one request carries (a hosted endpoint takes 25 MB; this stays under it).
pub const MAX_AUDIO_BYTES: usize = 24 * 1024 * 1024;
/// The longest audio one request carries, in seconds.
pub const MAX_AUDIO_SECS: f64 = 600.0;
/// The longest text one speech request carries, in characters (a hosted endpoint takes 4096).
pub const MAX_SPEECH_CHARS: usize = 1500;
/// A transcription may take this long, a speech request this long.
pub const STT_TIMEOUT_SECS: u64 = 60;
pub const TTS_TIMEOUT_SECS: u64 = 30;
/// Raw PCM from a speech endpoint is 24 kHz, 16-bit, mono (the documented `pcm` format of the OpenAI API).
pub const PCM_RATE: u32 = 24_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Stt,
    Tts,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stt => "stt",
            Self::Tts => "tts",
        }
    }
}

/// Why a request did not give audio or text, in the words the owner reads (`plain`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceError {
    /// The provider needs a key and none is stored.
    NoKey,
    /// 401 or 403.
    WrongKey,
    /// 429, or a payment-required answer: the free quota or the balance is used up.
    Quota,
    /// Over the size or length caps, or the provider said 413.
    TooLong(String),
    /// No answer, a refused connection, a timeout.
    Unreachable(String),
    /// Anything else the provider said; already cut short and free of the key.
    Other(String),
}

impl VoiceError {
    /// The error as a sentence naming the provider.
    pub fn plain(&self, provider: &str) -> String {
        match self {
            Self::NoKey => format!("{provider} needs an API key: add it in Settings -> Voice."),
            Self::WrongKey => format!("{provider} did not accept the key: check it in Settings -> Voice."),
            Self::Quota => format!("{provider}: the free quota or the balance is used up for now. Try later, or pick another provider."),
            Self::TooLong(why) => format!("{provider}: too long ({why})."),
            Self::Unreachable(why) => format!("{provider} is not reachable: {why}."),
            Self::Other(why) => format!("{provider} said: {why}"),
        }
    }

    /// The error of an HTTP status and the start of its body.
    pub fn from_status(status: u16, body: &str) -> Self {
        match status {
            401 | 403 => Self::WrongKey,
            402 | 429 => Self::Quota,
            413 => Self::TooLong("the provider refused the size".into()),
            _ => {
                let said = serde_json::from_str::<serde_json::Value>(body).ok().and_then(|v| v.pointer("/error/message").or_else(|| v.get("error")).or_else(|| v.get("detail")).and_then(|m| m.as_str().map(String::from)));
                let said = said.unwrap_or_else(|| body.to_string());
                Self::Other(format!("{status}: {}", kagent_core::util::truncate_str(said.replace('\n', " ").trim(), 200)))
            }
        }
    }
}

impl std::fmt::Display for VoiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.plain("the provider"))
    }
}

impl std::error::Error for VoiceError {}

/// What a transcription asks for.
#[derive(Debug, Clone)]
pub struct SttRequest {
    pub audio: Vec<u8>,
    /// `audio/wav`, `audio/ogg`, `audio/webm`, `audio/mpeg`...
    pub mime: String,
    /// `sl` or `en` when the language is known, else the provider detects it.
    pub language: Option<String>,
    pub model: String,
    /// The length of the audio when the caller knows it, in seconds (checked against `MAX_AUDIO_SECS`).
    pub seconds: Option<f64>,
}

/// What a transcription gives back.
#[derive(Debug, Clone, PartialEq)]
pub struct Transcript {
    pub text: String,
    /// A code (`sl`, `en`, or the provider's own word lower-cased) when the provider said.
    pub language: Option<String>,
    pub seconds: Option<f64>,
    /// The provider says it probably heard no speech, or did not understand it.
    pub low_confidence: bool,
}

/// What a speech request asks for.
#[derive(Debug, Clone)]
pub struct TtsRequest {
    pub text: String,
    pub model: String,
    pub voice: String,
    pub format: AudioFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    /// Raw 16-bit mono PCM at `PCM_RATE`: what the page plays.
    Pcm,
    /// Opus in an Ogg container: what Telegram's `sendVoice` takes.
    Opus,
    Mp3,
}

impl AudioFormat {
    /// The name of the `response_format` field.
    pub fn api_name(self) -> &'static str {
        match self {
            Self::Pcm => "pcm",
            Self::Opus => "opus",
            Self::Mp3 => "mp3",
        }
    }
}

/// Speech as it came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechAudio {
    pub bytes: Vec<u8>,
    pub format: AudioFormat,
    /// For `Pcm`: the sample rate.
    pub rate: u32,
}

/// The first language a code or a name says: `sl` for "Slovenian", `en` for "english".
pub fn language_code(said: &str) -> String {
    let lower = said.trim().to_lowercase();
    match lower.as_str() {
        "slovenian" | "slovene" | "sl" | "slv" => "sl".into(),
        "english" | "en" | "eng" => "en".into(),
        other => other.split(['-', '_']).next().unwrap_or(other).to_string(),
    }
}

#[async_trait]
pub trait SpeechToText: Send + Sync {
    async fn transcribe(&self, request: SttRequest) -> Result<Transcript, VoiceError>;
}

#[async_trait]
pub trait TextToSpeech: Send + Sync {
    async fn speak(&self, request: TtsRequest) -> Result<SpeechAudio, VoiceError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_become_plain_sentences_that_name_the_provider() {
        for (status, has) in [(401, "did not accept the key"), (403, "did not accept the key"), (429, "used up"), (402, "used up"), (413, "too long")] {
            let said = VoiceError::from_status(status, "{}").plain("Groq");
            assert!(said.starts_with("Groq") && said.contains(has), "{status}: {said}");
        }
        assert_eq!(VoiceError::NoKey.plain("OpenAI"), "OpenAI needs an API key: add it in Settings -> Voice.");
        assert!(VoiceError::Unreachable("connection refused".into()).plain("A local server").contains("not reachable: connection refused"));
        let other = VoiceError::from_status(400, r#"{"error":{"message":"invalid model\nwhisper-9","type":"x"}}"#);
        assert_eq!(other, VoiceError::Other("400: invalid model whisper-9".into()));
    }

    #[test]
    fn languages_have_one_spelling() {
        for (said, code) in [("Slovenian", "sl"), ("sl", "sl"), ("english", "en"), ("en-US", "en"), ("German", "german"), (" sl ", "sl")] {
            assert_eq!(language_code(said), code, "{said}");
        }
    }
}
