//! The OpenAI-compatible speech endpoints (voice-providers.md section 3): `POST <base>/audio/transcriptions` (multipart) and
//! `POST <base>/audio/speech` (JSON). OpenAI, Groq (the same shape at its own base) and a local server are this one adapter with another
//! base address. The key goes in a header and never into an error, a log line or a URL.

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::multipart::Multipart;
use super::{language_code, wav, AudioFormat, SpeechAudio, SpeechToText, SttRequest, TextToSpeech, Transcript, TtsRequest, VoiceError};
use super::{MAX_AUDIO_BYTES, MAX_AUDIO_SECS, MAX_SPEECH_CHARS, PCM_RATE, STT_TIMEOUT_SECS, TTS_TIMEOUT_SECS};

/// One endpoint pair: a base address (`https://api.groq.com/openai/v1`) and a key (empty for a local server that wants none).
#[derive(Clone)]
pub struct OpenAiSpeech {
    http: reqwest::Client,
    base: String,
    key: String,
}

impl std::fmt::Debug for OpenAiSpeech {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiSpeech").field("base", &self.base).field("key", &(!self.key.is_empty())).finish()
    }
}

/// An address the owner may type: http or https, a host, no credentials, query or fragment.
pub fn check_base(base: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(base.trim()).map_err(|_| "that is not an address (http://host:port/v1)".to_string())?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err("the address starts with http:// or https://".into());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("the address has no host".into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
        return Err("the address has no user, query or fragment".into());
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

impl OpenAiSpeech {
    /// `http` should not follow redirects: a key in a header must not travel to another host.
    pub fn new(http: reqwest::Client, base: &str, key: &str) -> Self {
        Self { http, base: base.trim_end_matches('/').to_string(), key: key.to_string() }
    }

    fn post(&self, path: &str, seconds: u64) -> reqwest::RequestBuilder {
        let r = self.http.post(format!("{}{path}", self.base)).timeout(Duration::from_secs(seconds));
        if self.key.is_empty() { r } else { r.bearer_auth(&self.key) }
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<(u16, Vec<u8>), VoiceError> {
        // A transport error is shown without its URL, and the key is not in the URL anyway.
        let response = request.send().await.map_err(|e| VoiceError::Unreachable(reason(e)))?;
        let status = response.status().as_u16();
        let bytes = response.bytes().await.map_err(|e| VoiceError::Unreachable(reason(e)))?;
        Ok((status, bytes.to_vec()))
    }
}

fn reason(e: reqwest::Error) -> String {
    let e = e.without_url();
    if e.is_timeout() {
        "no answer in time".into()
    } else if e.is_connect() {
        "the connection was refused or failed".into()
    } else {
        kagent_core::util::truncate_str(&e.to_string(), 120).to_string()
    }
}

/// What the answer of a speech-to-text request holds (`verbose_json`, or `json` for the gpt-4o models that give only text).
/// FIXTURES are from documentation, not recorded.
pub fn parse_transcript(body: &str) -> Result<Transcript, VoiceError> {
    let v: Value = serde_json::from_str(body).map_err(|_| {
        // A server may answer plain text for `text`; anything else is not an answer.
        VoiceError::Other(format!("the answer is not JSON: {}", kagent_core::util::truncate_str(body.trim(), 80)))
    })?;
    let text = v.get("text").and_then(Value::as_str).ok_or_else(|| VoiceError::Other("the answer has no text".into()))?.trim().to_string();
    let language = v.get("language").and_then(Value::as_str).filter(|l| !l.is_empty()).map(language_code);
    // The documentation shows the duration as a number for Groq and as a string for OpenAI.
    let seconds = v.get("duration").and_then(|d| d.as_f64().or_else(|| d.as_str().and_then(|s| s.parse().ok())));
    let segments = v.get("segments").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    // Whisper's own rule for a segment with no speech: a high no-speech probability or a low average log probability.
    let weak = |s: &Value| s.get("no_speech_prob").and_then(Value::as_f64).is_some_and(|p| p > 0.6) || s.get("avg_logprob").and_then(Value::as_f64).is_some_and(|p| p < -1.0);
    let low_confidence = !segments.is_empty() && segments.iter().all(weak);
    Ok(Transcript { text, language, seconds, low_confidence })
}

fn extension(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or("").trim() {
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/ogg" | "audio/opus" => "ogg",
        "audio/webm" => "webm",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" => "m4a",
        "audio/flac" => "flac",
        _ => "wav",
    }
}

#[async_trait]
impl SpeechToText for OpenAiSpeech {
    async fn transcribe(&self, request: SttRequest) -> Result<Transcript, VoiceError> {
        if request.audio.is_empty() {
            return Err(VoiceError::Other("there is no audio".into()));
        }
        if request.audio.len() > MAX_AUDIO_BYTES {
            return Err(VoiceError::TooLong(format!("{} MB is over the {} MB limit", request.audio.len() / (1024 * 1024), MAX_AUDIO_BYTES / (1024 * 1024))));
        }
        if request.seconds.is_some_and(|s| s > MAX_AUDIO_SECS) {
            return Err(VoiceError::TooLong(format!("over {} minutes", MAX_AUDIO_SECS as u32 / 60)));
        }
        // The gpt-4o transcribe models take only `json` or `text`: no language and no segments.
        let format = if request.model.starts_with("gpt-4o") { "json" } else { "verbose_json" };
        let mut form = Multipart::default().text("model", &request.model).text("response_format", format).text("temperature", "0");
        if let Some(language) = request.language.as_deref().filter(|l| !l.is_empty()) {
            form = form.text("language", language);
        }
        let (content_type, body) = form.file("file", &format!("audio.{}", extension(&request.mime)), &request.mime, &request.audio).finish();
        let (status, bytes) = self.send(self.post("/audio/transcriptions", STT_TIMEOUT_SECS).header("content-type", content_type).body(body)).await?;
        let text = String::from_utf8_lossy(&bytes);
        if !(200..300).contains(&status) {
            return Err(VoiceError::from_status(status, &text));
        }
        parse_transcript(&text)
    }
}

/// The request body of `/audio/speech`.
pub fn speech_body(request: &TtsRequest, format: &str) -> Value {
    json!({"model": request.model, "input": request.text, "voice": request.voice, "response_format": format})
}

#[async_trait]
impl TextToSpeech for OpenAiSpeech {
    async fn speak(&self, request: TtsRequest) -> Result<SpeechAudio, VoiceError> {
        let text = request.text.trim();
        if text.is_empty() {
            return Err(VoiceError::Other("there is no text to say".into()));
        }
        if text.chars().count() > MAX_SPEECH_CHARS {
            return Err(VoiceError::TooLong(format!("over {MAX_SPEECH_CHARS} characters")));
        }
        let request = TtsRequest { text: text.to_string(), ..request };
        let (mut status, mut bytes) = self.send(self.post("/audio/speech", TTS_TIMEOUT_SECS).json(&speech_body(&request, request.format.api_name()))).await?;
        // A server that cannot answer raw PCM refuses the format: ask for WAV, which every one of them has.
        if request.format == AudioFormat::Pcm && (status == 400 || status == 422) {
            (status, bytes) = self.send(self.post("/audio/speech", TTS_TIMEOUT_SECS).json(&speech_body(&request, "wav"))).await?;
        }
        if !(200..300).contains(&status) {
            return Err(VoiceError::from_status(status, &String::from_utf8_lossy(&bytes)));
        }
        if bytes.is_empty() {
            return Err(VoiceError::Other("the answer has no audio".into()));
        }
        match request.format {
            AudioFormat::Pcm => match wav::to_pcm16(&bytes) {
                Some((pcm, rate)) => Ok(SpeechAudio { bytes: pcm, format: AudioFormat::Pcm, rate }),
                None if bytes.starts_with(b"RIFF") => Err(VoiceError::Other("the server sent audio the page cannot play (not 16-bit mono WAV)".into())),
                None => Ok(SpeechAudio { bytes, format: AudioFormat::Pcm, rate: PCM_RATE }),
            },
            other => Ok(SpeechAudio { bytes, format: other, rate: 0 }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // FIXTURE: from documentation, not recorded (OpenAI's verbose_json of a transcription; the duration is a string there).
    const OPENAI_VERBOSE: &str = r#"{"task":"transcribe","language":"english","duration":"8.470000267028809","text":"The beach was a popular spot on a hot summer day.","segments":[{"id":0,"seek":0,"start":0.0,"end":3.2,"text":" The beach was a popular spot","tokens":[1],"temperature":0.0,"avg_logprob":-0.2860,"compression_ratio":1.2,"no_speech_prob":0.0105}]}"#;
    // FIXTURE: from documentation, not recorded (the json format of the gpt-4o transcribe models).
    const JSON_ONLY: &str = r#"{"text":"Odpri brskalnik.","usage":{"type":"tokens","input_tokens":14,"output_tokens":6,"total_tokens":20}}"#;
    // FIXTURE: from documentation, not recorded (a silent clip: every segment says no speech).
    const SILENCE: &str = r#"{"language":"english","duration":3.0,"text":"Thank you.","segments":[{"avg_logprob":-1.4,"no_speech_prob":0.92}]}"#;

    #[test]
    fn a_verbose_answer_gives_text_language_and_duration() {
        let t = parse_transcript(OPENAI_VERBOSE).unwrap();
        assert_eq!((t.text.as_str(), t.language.as_deref(), t.low_confidence), ("The beach was a popular spot on a hot summer day.", Some("en"), false));
        assert_eq!(t.seconds, Some(8.470000267028809), "a duration written as a string is read");
        let j = parse_transcript(JSON_ONLY).unwrap();
        assert_eq!((j.text.as_str(), j.language, j.seconds, j.low_confidence), ("Odpri brskalnik.", None, None, false));
    }

    #[test]
    fn silence_is_low_confidence_and_a_bad_answer_is_an_error() {
        assert!(parse_transcript(SILENCE).unwrap().low_confidence);
        assert!(matches!(parse_transcript("not json"), Err(VoiceError::Other(_))));
        assert!(matches!(parse_transcript(r#"{"duration":1}"#), Err(VoiceError::Other(_))));
    }

    #[test]
    fn an_address_is_http_with_a_host_and_nothing_else() {
        assert_eq!(check_base(" http://127.0.0.1:8000/v1/ ").unwrap(), "http://127.0.0.1:8000/v1");
        assert_eq!(check_base("https://speech.example.org/v1").unwrap(), "https://speech.example.org/v1");
        for bad in ["", "localhost:8000", "ftp://x/v1", "http://", "http://user:pw@host/v1", "http://host/v1?key=1", "http://host/v1#x", "file:///etc/passwd"] {
            assert!(check_base(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_key_is_never_in_what_the_debug_line_or_an_error_says() {
        let a = OpenAiSpeech::new(reqwest::Client::new(), "http://127.0.0.1:1/v1", "sk-secret-key-123");
        assert!(!format!("{a:?}").contains("sk-secret"));
        assert!(!VoiceError::from_status(401, "invalid key sk-secret-key-123").plain("OpenAI").contains("sk-secret"), "a 401 says nothing of the body");
    }

    #[tokio::test]
    async fn the_caps_refuse_before_any_request() {
        // Nothing listens at this address: a request would say "not reachable", the caps must answer first.
        let a = OpenAiSpeech::new(reqwest::Client::new(), "http://127.0.0.1:1/v1", "k");
        let big = SttRequest { audio: vec![0; MAX_AUDIO_BYTES + 1], mime: "audio/wav".into(), language: None, model: "whisper-1".into(), seconds: None };
        assert!(matches!(a.transcribe(big).await, Err(VoiceError::TooLong(_))));
        let long = SttRequest { audio: vec![0; 10], mime: "audio/wav".into(), language: None, model: "whisper-1".into(), seconds: Some(601.0) };
        assert!(matches!(a.transcribe(long).await, Err(VoiceError::TooLong(_))));
        let text = TtsRequest { text: "a".repeat(MAX_SPEECH_CHARS + 1), model: "tts-1".into(), voice: "alloy".into(), format: AudioFormat::Pcm };
        assert!(matches!(a.speak(text).await, Err(VoiceError::TooLong(_))));
        let down = TtsRequest { text: "hello".into(), model: "tts-1".into(), voice: "alloy".into(), format: AudioFormat::Pcm };
        assert!(matches!(a.speak(down).await, Err(VoiceError::Unreachable(_))));
    }
}
