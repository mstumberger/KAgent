//! The adapter a catalog entry's `api` names (voice-providers.md section 3): OpenAI-compatible, Deepgram or ElevenLabs, behind the two
//! traits. Also what the three share: sending a request and reading its answer, the reason of a transport error without its URL, and
//! the file name ending of an audio type.

use async_trait::async_trait;

use super::deepgram::DeepgramSpeech;
use super::elevenlabs::ElevenLabsSpeech;
use super::local::{LocalPiper, LocalWhisper};
use super::openai::OpenAiSpeech;
use super::{SpeechAudio, SpeechToText, SttRequest, TextToSpeech, Transcript, TtsRequest, VoiceError};

/// One of the three adapters, made from a catalog entry's `api`, a base address and a key; or one of the two local engines KAgent runs
/// (local-speech.md section 7), made by the daemon from what is installed.
#[derive(Debug, Clone)]
pub enum Adapter {
    OpenAi(OpenAiSpeech),
    Deepgram(DeepgramSpeech),
    ElevenLabs(ElevenLabsSpeech),
    Whisper(LocalWhisper),
    Piper(LocalPiper),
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
            Self::Whisper(a) => a.transcribe(request).await,
            Self::Piper(_) => Err(VoiceError::Other("Piper does text to speech only".into())),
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
            Self::Piper(a) => a.speak(request).await,
            Self::Whisper(_) => Err(VoiceError::Other("whisper.cpp does speech to text only".into())),
        }
    }
}

/// The most bytes of audio a speech answer may have: 1500 characters of speech as a 24 kHz WAV are about 5 MB.
pub const MAX_AUDIO_ANSWER: usize = 32 * 1024 * 1024;
/// The most bytes of a JSON answer (a transcript) or of any error body.
pub const MAX_TEXT_ANSWER: usize = 1024 * 1024;

/// Send a request and read its answer, its status and its bytes, a piece at a time: a successful answer up to `ok_cap` bytes, an error
/// body up to `MAX_TEXT_ANSWER`. Past that it stops reading: "the answer is too large". A transport error is said without its URL.
pub async fn send(request: reqwest::RequestBuilder, ok_cap: usize) -> Result<(u16, Vec<u8>), VoiceError> {
    let mut response = request.send().await.map_err(|e| VoiceError::Unreachable(reason(e)))?;
    let status = response.status().as_u16();
    let cap = if (200..300).contains(&status) { ok_cap } else { MAX_TEXT_ANSWER };
    if response.content_length().is_some_and(|n| n > cap as u64) {
        return Err(VoiceError::Other("the answer is too large".into()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| VoiceError::Unreachable(reason(e)))? {
        if body.len() + chunk.len() > cap {
            return Err(VoiceError::Other("the answer is too large".into()));
        }
        body.extend_from_slice(&chunk);
    }
    Ok((status, body))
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
    use crate::voice::{AudioFormat, TtsRequest};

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

    /// A server on loopback that reads a request and answers `status` with `total` bytes, written 1 MB at a time, then closes.
    async fn streaming(status: &'static str, total: usize) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                tokio::spawn(async move {
                    // The request: its head, then as many bytes as its Content-Length says.
                    let mut got = Vec::new();
                    let mut buf = [0u8; 8192];
                    loop {
                        let Ok(n) = s.read(&mut buf).await else { return };
                        if n == 0 {
                            return;
                        }
                        got.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&got).to_ascii_lowercase();
                        if let Some(end) = text.find("\r\n\r\n") {
                            let len = text.lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                            if got.len() >= end + 4 + len {
                                break;
                            }
                        }
                    }
                    let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n");
                    if s.write_all(head.as_bytes()).await.is_err() {
                        return;
                    }
                    let chunk = vec![b'a'; 1024 * 1024];
                    let mut sent = 0;
                    while sent < total {
                        let n = chunk.len().min(total - sent);
                        if s.write_all(&chunk[..n]).await.is_err() {
                            return;
                        }
                        sent += n;
                    }
                    let _ = s.shutdown().await;
                });
            }
        });
        format!("http://{addr}/v1")
    }

    fn tts(format: AudioFormat) -> TtsRequest {
        TtsRequest { text: "Hello.".into(), model: "tts-1".into(), voice: "alloy".into(), format }
    }

    fn stt() -> SttRequest {
        SttRequest { audio: vec![1, 2, 3], mime: "audio/wav".into(), language: None, model: "whisper-1".into(), seconds: None }
    }

    #[tokio::test]
    async fn an_answer_past_its_cap_is_not_read_to_the_end() {
        let too_large = VoiceError::Other("the answer is too large".into());
        // Audio: 40 MB is past the cap of an audio answer.
        let a = OpenAiSpeech::new(reqwest::Client::new(), &streaming("200 OK", 40 * 1024 * 1024).await, "k");
        assert_eq!(a.speak(tts(AudioFormat::Mp3)).await.unwrap_err(), too_large);
        // A transcript (JSON) or an error body: 3 MB is past the cap of a text answer.
        let a = OpenAiSpeech::new(reqwest::Client::new(), &streaming("200 OK", 3 * 1024 * 1024).await, "k");
        assert_eq!(a.transcribe(stt()).await.unwrap_err(), too_large);
        let a = OpenAiSpeech::new(reqwest::Client::new(), &streaming("500 Internal Server Error", 3 * 1024 * 1024).await, "k");
        assert_eq!(a.speak(tts(AudioFormat::Mp3)).await.unwrap_err(), too_large);
        // Under the cap an answer is read whole: 2 MB of audio (far more than 1500 characters of speech make).
        let a = OpenAiSpeech::new(reqwest::Client::new(), &streaming("200 OK", 2 * 1024 * 1024).await, "k");
        assert_eq!(a.speak(tts(AudioFormat::Mp3)).await.unwrap().bytes.len(), 2 * 1024 * 1024);
    }
}
