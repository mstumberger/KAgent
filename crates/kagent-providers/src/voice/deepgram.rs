//! Deepgram (voice-providers.md sections 10.1 and 10.2): `POST <base>/v1/listen` with the audio as the body, and `POST <base>/v1/speak`
//! with `{"text"}`. The key goes in `Authorization: Token <key>` and never into an error, a log line or a URL. The wire format is from
//! Deepgram's documentation (read 2026-12-15); what it does not say is not guessed.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::adapter::{bare_mime, check_audio, check_text, pcm_of, send, MAX_AUDIO_ANSWER, MAX_TEXT_ANSWER};
use super::{language_code, AudioFormat, SpeechAudio, SpeechToText, SttRequest, TextToSpeech, Transcript, TtsRequest, VoiceError};
use super::{MAX_SPEECH_CHARS, PCM_RATE, STT_TIMEOUT_SECS, TTS_TIMEOUT_SECS};

/// Said for Deepgram's `504`: a pre-recorded request that runs over 10 minutes (Nova, Base, Enhanced) is stopped.
pub const TOO_LONG_504: &str = "Deepgram stops a request that runs over 10 minutes (504): send a shorter recording";

#[derive(Clone)]
pub struct DeepgramSpeech {
    http: reqwest::Client,
    base: String,
    key: String,
    /// The most characters one speech request carries. The documentation gives no limit: section 3's cap, unless changed.
    max_chars: usize,
}

impl std::fmt::Debug for DeepgramSpeech {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeepgramSpeech").field("base", &self.base).field("key", &(!self.key.is_empty())).finish()
    }
}

/// The query of a speech request for a format: only combinations the documentation lists.
pub fn speak_query(model: &str, format: AudioFormat) -> Vec<(&'static str, String)> {
    let mut q = vec![("model", model.to_string())];
    let rest: &[(&str, &str)] = match format {
        // A WAV container: its header says the rate and the sample size, checked when the PCM is cut out.
        AudioFormat::Pcm => &[("encoding", "linear16"), ("container", "wav"), ("sample_rate", "24000")],
        // Ogg is what Telegram's voice note takes.
        AudioFormat::Opus => &[("encoding", "opus"), ("container", "ogg"), ("sample_rate", "48000")],
        AudioFormat::Mp3 => &[("encoding", "mp3"), ("bit_rate", "48000")],
    };
    q.extend(rest.iter().map(|(k, v)| (*k, v.to_string())));
    q
}

/// The query of a transcription: the model, smart formatting, and the language when it is known, else detection.
pub fn listen_query(model: &str, language: Option<&str>) -> Vec<(&'static str, String)> {
    let mut q = vec![("model", model.to_string()), ("smart_format", "true".into())];
    match language.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => q.push(("language", l.to_string())),
        None => q.push(("detect_language", "true".into())),
    }
    q
}

/// The transcript of an answer: `results.channels[0].alternatives[0].transcript`. FIXTURES are from documentation, not recorded.
pub fn parse_listen(body: &str, language: Option<&str>) -> Result<Transcript, VoiceError> {
    let v: Value = serde_json::from_str(body).map_err(|_| VoiceError::Other(format!("the answer is not JSON: {}", kagent_core::util::truncate_str(body.trim(), 80))))?;
    let text = v.pointer("/results/channels/0/alternatives/0/transcript").and_then(Value::as_str).ok_or_else(|| VoiceError::Other("the answer has no transcript".into()))?;
    // The page does not say where a detected language is: only the hint the caller gave is known.
    let language = language.map(str::trim).filter(|l| !l.is_empty()).map(language_code);
    Ok(Transcript { text: text.trim().to_string(), language, seconds: None, low_confidence: false })
}

/// The error of a status: Deepgram's 504 is the 10 minute limit; the rest as every provider's.
fn error_of(status: u16, body: &[u8], key: &str) -> VoiceError {
    if status == 504 {
        return VoiceError::TooLong(TOO_LONG_504.into());
    }
    VoiceError::from_status(status, &String::from_utf8_lossy(body), key)
}

impl DeepgramSpeech {
    /// `http` should not follow redirects: a key in a header must not travel to another host.
    pub fn new(http: reqwest::Client, base: &str, key: &str) -> Self {
        Self { http, base: base.trim_end_matches('/').to_string(), key: key.to_string(), max_chars: MAX_SPEECH_CHARS }
    }

    /// Another cap of characters per speech request (the documentation gives none).
    pub fn with_max_chars(self, max_chars: usize) -> Self {
        Self { max_chars, ..self }
    }

    fn post(&self, path: &str, query: &[(&str, String)], seconds: u64) -> reqwest::RequestBuilder {
        self.http.post(format!("{}{path}", self.base)).query(query).header("authorization", format!("Token {}", self.key)).timeout(Duration::from_secs(seconds))
    }
}

#[async_trait]
impl SpeechToText for DeepgramSpeech {
    async fn transcribe(&self, request: SttRequest) -> Result<Transcript, VoiceError> {
        check_audio(&request)?;
        let query = listen_query(&request.model, request.language.as_deref());
        let call = self.post("/v1/listen", &query, STT_TIMEOUT_SECS).header("content-type", bare_mime(&request.mime)).body(request.audio);
        let (status, bytes) = send(call, MAX_TEXT_ANSWER).await?;
        if !(200..300).contains(&status) {
            return Err(error_of(status, &bytes, &self.key));
        }
        // The key is cut out before any part of the answer can be shown (cut short).
        parse_listen(&super::hide_key(&String::from_utf8_lossy(&bytes), &self.key), request.language.as_deref())
    }
}

#[async_trait]
impl TextToSpeech for DeepgramSpeech {
    async fn speak(&self, request: TtsRequest) -> Result<SpeechAudio, VoiceError> {
        let text = check_text(&request.text, self.max_chars)?;
        // The voice is part of the model (Aura): `request.voice` is not sent.
        let call = self.post("/v1/speak", &speak_query(&request.model, request.format), TTS_TIMEOUT_SECS).json(&json!({"text": text}));
        let (status, bytes) = send(call, MAX_AUDIO_ANSWER).await?;
        if !(200..300).contains(&status) {
            return Err(error_of(status, &bytes, &self.key));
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

    // FIXTURE: from documentation, not recorded (the shape of a pre-recorded answer: metadata and results).
    const LISTEN: &str = r#"{"metadata":{"request_id":"r1","channels":1},"results":{"channels":[{"alternatives":[{"transcript":" Odpri brskalnik. ","confidence":0.98,"words":[{"word":"odpri","start":0.1,"end":0.4,"confidence":0.99}]}]}]}}"#;
    const EMPTY: &str = r#"{"metadata":{},"results":{"channels":[{"alternatives":[{"transcript":"","words":[]}]}]}}"#;

    #[test]
    fn the_transcript_is_read_from_its_path_and_the_language_is_only_the_hint() {
        let t = parse_listen(LISTEN, Some("sl")).unwrap();
        assert_eq!((t.text.as_str(), t.language.as_deref(), t.seconds, t.low_confidence), ("Odpri brskalnik.", Some("sl"), None, false));
        assert_eq!(parse_listen(LISTEN, None).unwrap().language, None, "a detected language is not read: the page does not say where it is");
        assert_eq!(parse_listen(EMPTY, None).unwrap().text, "", "an empty transcript is an answer with no text");
        for bad in ["{}", r#"{"results":{"channels":[]}}"#, r#"{"results":{"channels":[{"alternatives":[{}]}]}}"#] {
            assert_eq!(parse_listen(bad, None), Err(VoiceError::Other("the answer has no transcript".into())), "{bad}");
        }
        assert!(matches!(parse_listen("<html>", None), Err(VoiceError::Other(m)) if m.starts_with("the answer is not JSON")));
    }

    #[test]
    fn the_queries_are_the_documented_ones() {
        assert_eq!(listen_query("nova-3", None), [("model", "nova-3".to_string()), ("smart_format", "true".into()), ("detect_language", "true".into())]);
        assert_eq!(listen_query("nova-3", Some(" sl ")).last(), Some(&("language", "sl".to_string())));
        let q = |f| speak_query("aura-2-thalia-en", f).into_iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
        assert_eq!(q(AudioFormat::Pcm), "model=aura-2-thalia-en&encoding=linear16&container=wav&sample_rate=24000");
        assert_eq!(q(AudioFormat::Opus), "model=aura-2-thalia-en&encoding=opus&container=ogg&sample_rate=48000");
        assert_eq!(q(AudioFormat::Mp3), "model=aura-2-thalia-en&encoding=mp3&bit_rate=48000");
    }

    #[test]
    fn a_504_is_the_ten_minute_limit_and_the_key_is_in_no_message() {
        assert_eq!(error_of(504, b"Gateway Timeout", ""), VoiceError::TooLong(TOO_LONG_504.into()));
        assert!(error_of(504, b"", "").plain("Deepgram").contains("over 10 minutes"));
        assert_eq!(error_of(401, b"{\"err_msg\":\"bad key dg-secret\"}", ""), VoiceError::WrongKey);
        assert_eq!(error_of(400, br#"{"err_code":"Bad Request","err_msg":"Invalid Request"}"#, ""), VoiceError::Other("400: Invalid Request".into()));
        let a = DeepgramSpeech::new(reqwest::Client::new(), "http://127.0.0.1:1", "dg-secret-123");
        assert!(!format!("{a:?}").contains("dg-secret"));
    }

    #[tokio::test]
    async fn the_caps_refuse_before_any_request() {
        // Nothing listens at this address: a request would say "not reachable", the caps answer first.
        let a = DeepgramSpeech::new(reqwest::Client::new(), "http://127.0.0.1:1", "k").with_max_chars(10);
        let tts = |text: &str| TtsRequest { text: text.into(), model: "aura-2-thalia-en".into(), voice: String::new(), format: AudioFormat::Pcm };
        assert!(matches!(a.speak(tts("eleven chars")).await, Err(VoiceError::TooLong(_))));
        assert!(matches!(a.speak(tts("  ")).await, Err(VoiceError::Other(_))));
        assert!(matches!(a.speak(tts("ten chars.")).await, Err(VoiceError::Unreachable(_))));
        let long = SttRequest { audio: vec![0; 10], mime: "audio/wav".into(), language: None, model: "nova-3".into(), seconds: Some(601.0) };
        assert!(matches!(a.transcribe(long).await, Err(VoiceError::TooLong(_))));
    }
}
