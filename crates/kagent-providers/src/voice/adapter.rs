//! The adapter a catalog entry's `api` names (voice-providers.md section 3): OpenAI-compatible, Deepgram or ElevenLabs, behind the two
//! traits. Also what the three share: sending a request and reading its answer, the reason of a transport error without its URL, and
//! the file name ending of an audio type.

use async_trait::async_trait;

use super::deepgram::DeepgramSpeech;
use super::elevenlabs::ElevenLabsSpeech;
use super::openai::OpenAiSpeech;
use super::{SpeechAudio, SpeechToText, SttRequest, TextToSpeech, Transcript, TtsRequest, VoiceError};

/// One of the three adapters, made from a catalog entry's `api`, a base address and a key.
#[derive(Debug, Clone)]
pub enum Adapter {
    OpenAi(OpenAiSpeech),
    Deepgram(DeepgramSpeech),
    ElevenLabs(ElevenLabsSpeech),
}

impl Adapter {
    /// `api` is the catalog field (`openai`, `deepgram`, `elevenlabs`); anything else is the OpenAI-compatible adapter, the default.
    /// `http` should not follow redirects: a key in a header must not travel to another host.
    pub fn new(api: &str, http: reqwest::Client, base: &str, key: &str) -> Self {
        match api {
            "deepgram" => Self::Deepgram(DeepgramSpeech::new(http, base, key)),
            "elevenlabs" => Self::ElevenLabs(ElevenLabsSpeech::new(http, base, key)),
            _ => Self::OpenAi(OpenAiSpeech::new(http, base, key)),
        }
    }
}

#[async_trait]
impl SpeechToText for Adapter {
    async fn transcribe(&self, request: SttRequest) -> Result<Transcript, VoiceError> {
        match self {
            Self::OpenAi(a) => a.transcribe(request).await,
            Self::Deepgram(a) => a.transcribe(request).await,
            Self::ElevenLabs(a) => a.transcribe(request).await,
        }
    }
}

#[async_trait]
impl TextToSpeech for Adapter {
    async fn speak(&self, request: TtsRequest) -> Result<SpeechAudio, VoiceError> {
        match self {
            Self::OpenAi(a) => a.speak(request).await,
            Self::Deepgram(a) => a.speak(request).await,
            Self::ElevenLabs(a) => a.speak(request).await,
        }
    }
}

/// Send a request and read the whole answer: its status and its bytes. A transport error is said without its URL.
pub async fn send(request: reqwest::RequestBuilder) -> Result<(u16, Vec<u8>), VoiceError> {
    let response = request.send().await.map_err(|e| VoiceError::Unreachable(reason(e)))?;
    let status = response.status().as_u16();
    let bytes = response.bytes().await.map_err(|e| VoiceError::Unreachable(reason(e)))?;
    Ok((status, bytes.to_vec()))
}

/// Why a request got no answer, without its URL.
pub fn reason(e: reqwest::Error) -> String {
    let e = e.without_url();
    if e.is_timeout() {
        "no answer in time".into()
    } else if e.is_connect() {
        "the connection was refused or failed".into()
    } else {
        kagent_core::util::truncate_str(&e.to_string(), 120).to_string()
    }
}

/// The type of an audio without its parameters (`audio/ogg; codecs=opus` is `audio/ogg`), lower-cased; `audio/wav` when empty.
pub fn bare_mime(mime: &str) -> String {
    let m = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if m.is_empty() {
        "audio/wav".into()
    } else {
        m
    }
}

/// The file name ending of an audio type, for the `file` part of a multipart request.
pub fn extension(mime: &str) -> &'static str {
    match bare_mime(mime).as_str() {
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/ogg" | "audio/opus" => "ogg",
        "audio/webm" => "webm",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" => "m4a",
        "audio/flac" => "flac",
        _ => "wav",
    }
}

/// The caps of voice-providers.md section 3 every speech-to-text request is checked against before it is sent.
pub fn check_audio(request: &SttRequest) -> Result<(), VoiceError> {
    use super::{MAX_AUDIO_BYTES, MAX_AUDIO_SECS};
    if request.audio.is_empty() {
        return Err(VoiceError::Other("there is no audio".into()));
    }
    if request.audio.len() > MAX_AUDIO_BYTES {
        return Err(VoiceError::TooLong(format!("{} MB is over the {} MB limit", request.audio.len() / (1024 * 1024), MAX_AUDIO_BYTES / (1024 * 1024))));
    }
    if request.seconds.is_some_and(|s| s > MAX_AUDIO_SECS) {
        return Err(VoiceError::TooLong(format!("over {} minutes", MAX_AUDIO_SECS as u32 / 60)));
    }
    Ok(())
}

/// The text of a speech request, trimmed, checked against `max` characters before it is sent.
pub fn check_text(text: &str, max: usize) -> Result<String, VoiceError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(VoiceError::Other("there is no text to say".into()));
    }
    if text.chars().count() > max {
        return Err(VoiceError::TooLong(format!("over {max} characters")));
    }
    Ok(text.to_string())
}

/// PCM audio from a speech answer: the PCM of a 16-bit mono WAV with its own rate, or the body as raw PCM at `rate` when it is no WAV.
pub fn pcm_of(bytes: Vec<u8>, rate: u32) -> Result<SpeechAudio, VoiceError> {
    if bytes.is_empty() {
        return Err(VoiceError::Other("the answer has no audio".into()));
    }
    match super::wav::to_pcm16(&bytes) {
        Some((pcm, rate)) => Ok(SpeechAudio { bytes: pcm, format: super::AudioFormat::Pcm, rate }),
        None if bytes.starts_with(b"RIFF") => Err(VoiceError::Other("the server sent audio the page cannot play (not 16-bit mono WAV)".into())),
        None => Ok(SpeechAudio { bytes, format: super::AudioFormat::Pcm, rate }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::AudioFormat;

    #[test]
    fn the_api_field_names_the_adapter_and_openai_is_the_default() {
        let http = reqwest::Client::new();
        assert!(matches!(Adapter::new("deepgram", http.clone(), "https://api.deepgram.com", "k"), Adapter::Deepgram(_)));
        assert!(matches!(Adapter::new("elevenlabs", http.clone(), "https://api.elevenlabs.io", "k"), Adapter::ElevenLabs(_)));
        assert!(matches!(Adapter::new("", http.clone(), "https://api.openai.com/v1", "k"), Adapter::OpenAi(_)));
        assert!(matches!(Adapter::new("openai", http, "https://api.openai.com/v1", "k"), Adapter::OpenAi(_)));
    }

    #[test]
    fn a_type_loses_its_parameters_and_has_an_ending() {
        assert_eq!(bare_mime("Audio/OGG; codecs=opus"), "audio/ogg");
        assert_eq!(bare_mime(""), "audio/wav");
        assert_eq!((extension("audio/ogg; codecs=opus"), extension("audio/mpeg"), extension("x/unknown")), ("ogg", "mp3", "wav"));
    }

    #[test]
    fn a_wav_answer_keeps_its_rate_and_a_raw_one_takes_the_asked_rate() {
        let pcm: Vec<u8> = (0..100i16).flat_map(i16::to_le_bytes).collect();
        let a = pcm_of(crate::voice::wav::from_pcm16(&pcm, 22_050), 24_000).unwrap();
        assert_eq!((a.rate, a.bytes.len(), a.format), (22_050, pcm.len(), AudioFormat::Pcm));
        assert_eq!(pcm_of(pcm.clone(), 24_000).unwrap().rate, 24_000);
        assert!(pcm_of(Vec::new(), 24_000).is_err());
    }
}
