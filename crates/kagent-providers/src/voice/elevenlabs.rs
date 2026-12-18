//! ElevenLabs (voice-providers.md sections 10.3 and 10.4): `POST <host>/v1/text-to-speech/<voice_id>` with `{"text", "model_id"}`, and
//! `POST <host>/v1/speech-to-text` (Scribe, multipart). The key goes in `xi-api-key` and never into an error, a log line or a URL. The
//! host is one of the documented ones; the voice id is checked before it becomes a path segment. From ElevenLabs' documentation (read
//! 2026-12-15); what it does not say is not guessed.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::adapter::{check_audio, check_text, extension, pcm_of, send, MAX_AUDIO_ANSWER, MAX_TEXT_ANSWER};
use super::multipart::Multipart;
use super::{language_code, AudioFormat, SpeechAudio, SpeechToText, SttRequest, TextToSpeech, Transcript, TtsRequest, VoiceError};
use super::{MAX_SPEECH_CHARS, PCM_RATE, STT_TIMEOUT_SECS, TTS_TIMEOUT_SECS};

/// The documented hosts: the default (`""`) and the regional ones, by the value of `voice.elevenlabsRegion`.
pub const REGIONS: [(&str, &str); 5] = [
    ("", "https://api.elevenlabs.io"),
    ("us", "https://api.us.elevenlabs.io"),
    ("eu", "https://api.eu.residency.elevenlabs.io"),
    ("in", "https://api.in.residency.elevenlabs.io"),
    ("sg", "https://api.sg.residency.elevenlabs.io"),
];

/// The characters one request takes, by model (the documentation's table).
pub const CHAR_LIMITS: [(&str, usize); 6] =
    [("eleven_v4", 100_000), ("eleven_v3", 5_000), ("eleven_flash_v2_5", 40_000), ("eleven_flash_v2", 30_000), ("eleven_multilingual_v2", 10_000), ("eleven_multilingual_v1", 10_000)];

/// Refused before a request: the documentation does not say the Opus output comes in Ogg, which Telegram needs.
pub const NO_OGG: &str = "ElevenLabs does not say its Opus comes in Ogg: MP3 is used";

/// The host of a region, or `None` for a value outside the documented set.
pub fn host(region: &str) -> Option<&'static str> {
    REGIONS.iter().find(|(r, _)| *r == region.trim()).map(|(_, h)| *h)
}

/// The characters one request may carry with `model`: the table's, a model not in it the smallest; never over section 3's cap.
pub fn char_limit(model: &str) -> usize {
    let smallest = CHAR_LIMITS.iter().map(|(_, n)| *n).min().unwrap_or(MAX_SPEECH_CHARS);
    CHAR_LIMITS.iter().find(|(m, _)| *m == model).map_or(smallest, |(_, n)| *n).min(MAX_SPEECH_CHARS)
}

/// A voice id is a path segment: 1 to 64 ASCII letters, digits, `_` or `-`. Nothing else reaches the URL.
pub fn check_voice_id(id: &str) -> Result<&str, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("ElevenLabs needs a voice id".into());
    }
    if id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("a voice id is 1 to 64 letters, digits, _ or -".into());
    }
    Ok(id)
}

/// The `output_format` of a format; `None` when ElevenLabs cannot give it as KAgent needs it.
pub fn output_format(format: AudioFormat) -> Option<&'static str> {
    match format {
        // 24 kHz is under the 44.1 kHz that needs the Pro tier; the WAV header says the rate and the sample size.
        AudioFormat::Pcm => Some("wav_24000"),
        // The default, which every tier has (192 kbps needs Creator).
        AudioFormat::Mp3 => Some("mp3_44100_128"),
        AudioFormat::Opus => None,
    }
}

/// The text of a Scribe answer, and its language. FIXTURES are from documentation, not recorded.
pub fn parse_scribe(body: &str) -> Result<Transcript, VoiceError> {
    let v: Value = serde_json::from_str(body).map_err(|_| VoiceError::Other(format!("the answer is not JSON: {}", kagent_core::util::truncate_str(body.trim(), 80))))?;
    let text = v.get("text").and_then(Value::as_str).ok_or_else(|| VoiceError::Other("the answer has no text".into()))?;
    let language = v.get("language_code").and_then(Value::as_str).filter(|l| !l.trim().is_empty()).map(language_code);
    Ok(Transcript { text: text.trim().to_string(), language, seconds: None, low_confidence: false })
}

#[derive(Clone)]
pub struct ElevenLabsSpeech {
    http: reqwest::Client,
    base: String,
    key: String,
}

impl std::fmt::Debug for ElevenLabsSpeech {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ElevenLabsSpeech").field("base", &self.base).field("key", &(!self.key.is_empty())).finish()
    }
}

impl ElevenLabsSpeech {
    /// `base` is a host of `REGIONS` (the daemon takes it from there). `http` should not follow redirects.
    pub fn new(http: reqwest::Client, base: &str, key: &str) -> Self {
        Self { http, base: base.trim_end_matches('/').to_string(), key: key.to_string() }
    }

    fn post(&self, path: &str, seconds: u64) -> reqwest::RequestBuilder {
        self.http.post(format!("{}{path}", self.base)).header("xi-api-key", &self.key).timeout(Duration::from_secs(seconds))
    }
}

#[async_trait]
impl SpeechToText for ElevenLabsSpeech {
    async fn transcribe(&self, request: SttRequest) -> Result<Transcript, VoiceError> {
        check_audio(&request)?;
        if request.seconds.is_some_and(|s| s < 0.1) {
            return Err(VoiceError::Other("the audio is shorter than 100 ms".into()));
        }
        let mut form = Multipart::default().text("model_id", &request.model);
        if let Some(language) = request.language.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
            form = form.text("language_code", language);
        }
        let (content_type, body) = form.file("file", &format!("audio.{}", extension(&request.mime)), &request.mime, &request.audio).finish();
        let (status, bytes) = send(self.post("/v1/speech-to-text", STT_TIMEOUT_SECS).header("content-type", content_type).body(body), MAX_TEXT_ANSWER).await?;
        // The key is cut out before any part of the answer can be shown (cut short).
        let text = super::hide_key(&String::from_utf8_lossy(&bytes), &self.key);
        // 202 is the answer of a webhook request, which KAgent never makes.
        if status != 200 {
            return Err(VoiceError::from_status(status, &text, &self.key));
        }
        parse_scribe(&text)
    }
}

#[async_trait]
impl TextToSpeech for ElevenLabsSpeech {
    async fn speak(&self, request: TtsRequest) -> Result<SpeechAudio, VoiceError> {
        let format = output_format(request.format).ok_or_else(|| VoiceError::Other(NO_OGG.into()))?;
        let voice = check_voice_id(&request.voice).map_err(VoiceError::Other)?;
        let text = check_text(&request.text, char_limit(&request.model))?;
        let call = self.post(&format!("/v1/text-to-speech/{voice}"), TTS_TIMEOUT_SECS).query(&[("output_format", format)]).json(&json!({"text": text, "model_id": request.model}));
        let (status, bytes) = send(call, MAX_AUDIO_ANSWER).await?;
        if !(200..300).contains(&status) {
            return Err(VoiceError::from_status(status, &String::from_utf8_lossy(&bytes), &self.key));
        }
        match request.format {
            AudioFormat::Pcm => pcm_of(bytes, PCM_RATE),
            _ if bytes.is_empty() => Err(VoiceError::Other("the answer has no audio".into())),
            other => Ok(SpeechAudio { bytes, format: other, rate: 0 }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // FIXTURE: from documentation, not recorded (a Scribe answer: language, probability, text, words).
    const SCRIBE: &str = r#"{"language_code":"slv","language_probability":0.97,"text":" Odpri brskalnik. ","words":[{"text":"Odpri","type":"word","start":0.1,"end":0.4,"speaker_id":"speaker_0","logprob":-0.1}]}"#;

    #[test]
    fn a_scribe_answer_gives_its_text_and_language() {
        let t = parse_scribe(SCRIBE).unwrap();
        assert_eq!((t.text.as_str(), t.language.as_deref(), t.seconds, t.low_confidence), ("Odpri brskalnik.", Some("sl"), None, false));
        let empty = parse_scribe(r#"{"text":"","words":[]}"#).unwrap();
        assert_eq!((empty.text.as_str(), empty.language), ("", None));
        assert_eq!(parse_scribe(r#"{"language_code":"en"}"#), Err(VoiceError::Other("the answer has no text".into())));
        assert!(matches!(parse_scribe("nope"), Err(VoiceError::Other(m)) if m.starts_with("the answer is not JSON")));
    }

    #[test]
    fn only_the_documented_hosts_and_a_plain_voice_id_are_taken() {
        assert_eq!(host(""), Some("https://api.elevenlabs.io"));
        assert_eq!(host("eu"), Some("https://api.eu.residency.elevenlabs.io"));
        for bad in ["evil.example.com", "https://api.elevenlabs.io.evil", "EU", "de", "../"] {
            assert_eq!(host(bad), None, "{bad}");
        }
        assert!(REGIONS.iter().all(|(_, h)| h.starts_with("https://") && h.ends_with(".elevenlabs.io")));
        assert_eq!(check_voice_id(" 21m00Tcm4TlvDq8ikWAM "), Ok("21m00Tcm4TlvDq8ikWAM"));
        for bad in ["", "../../v1/user", "a/b", "a.b", "a b", "a%2Fb", "a?x=1", "a#b", &"x".repeat(65), "voix\u{e9}"] {
            assert!(check_voice_id(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_character_limit_is_the_models_and_never_over_the_cap() {
        assert_eq!(CHAR_LIMITS.iter().find(|(m, _)| *m == "eleven_v3").map(|(_, n)| *n), Some(5_000));
        assert_eq!(char_limit("eleven_multilingual_v2"), MAX_SPEECH_CHARS.min(10_000));
        assert_eq!(char_limit("a_model_not_in_the_table"), MAX_SPEECH_CHARS.min(5_000));
        assert_eq!((output_format(AudioFormat::Pcm), output_format(AudioFormat::Mp3), output_format(AudioFormat::Opus)), (Some("wav_24000"), Some("mp3_44100_128"), None));
    }

    #[tokio::test]
    async fn bad_requests_are_refused_before_any_request() {
        // Nothing listens at this address: a request would say "not reachable", the checks answer first.
        let a = ElevenLabsSpeech::new(reqwest::Client::new(), "http://127.0.0.1:1", "xi-secret-123");
        assert!(!format!("{a:?}").contains("xi-secret"));
        let tts = |voice: &str, text: String, format| TtsRequest { text, model: "eleven_multilingual_v2".into(), voice: voice.into(), format };
        assert_eq!(a.speak(tts("abc", "hi".into(), AudioFormat::Opus)).await, Err(VoiceError::Other(NO_OGG.into())));
        assert!(matches!(a.speak(tts("../x", "hi".into(), AudioFormat::Mp3)).await, Err(VoiceError::Other(m)) if m.contains("voice id")));
        assert!(matches!(a.speak(tts("", "hi".into(), AudioFormat::Mp3)).await, Err(VoiceError::Other(m)) if m.contains("needs a voice id")));
        assert!(matches!(a.speak(tts("abc", "a".repeat(char_limit("eleven_multilingual_v2") + 1), AudioFormat::Mp3)).await, Err(VoiceError::TooLong(_))));
        assert!(matches!(a.speak(tts("abc", "hi".into(), AudioFormat::Mp3)).await, Err(VoiceError::Unreachable(_))));
        let short = SttRequest { audio: vec![0; 10], mime: "audio/wav".into(), language: None, model: "scribe_v3".into(), seconds: Some(0.05) };
        assert!(matches!(a.transcribe(short).await, Err(VoiceError::Other(m)) if m.contains("100 ms")));
    }
}
