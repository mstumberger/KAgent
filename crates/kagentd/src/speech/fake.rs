//! A fake speech server on loopback for the tests: OpenAI-compatible, and the paths of Deepgram and ElevenLabs (voice-providers.md section
//! 10). It records each request and answers what the test scripted. No network and no key of any provider is used. The shapes are from
//! documentation, not recorded.

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;

#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    /// The query as sent, empty when there is none.
    pub query: String,
    pub authorization: Option<String>,
    pub xi_api_key: Option<String>,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// What the server answers, changed by the test.
pub struct Script {
    pub stt: (u16, String),
    pub tts: (u16, Vec<u8>),
    /// A second answer for a `pcm` request: when set, a `pcm` speech request gets this status first (a server with no raw PCM).
    pub refuse_pcm: bool,
}

#[derive(Clone)]
pub struct Fake {
    pub base: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
    pub script: Arc<Mutex<Script>>,
}

async fn answer(State(f): State<Fake>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let header = |n: &str| headers.get(n).and_then(|v| v.to_str().ok()).map(String::from);
    let seen = Seen {
        method: method.to_string(),
        path: uri.path().to_string(),
        query: uri.query().unwrap_or("").to_string(),
        authorization: header("authorization"),
        xi_api_key: header("xi-api-key"),
        content_type: header("content-type").unwrap_or_default(),
        body: body.to_vec(),
    };
    f.seen.lock().unwrap().push(seen);
    let script = f.script.lock().unwrap();
    // Deepgram's and ElevenLabs' paths answer what the test scripted for the kind.
    if uri.path() == "/v1/listen" || uri.path() == "/v1/speech-to-text" {
        let (status, text) = script.stt.clone();
        return (StatusCode::from_u16(status).unwrap(), text).into_response();
    }
    if uri.path() == "/v1/speak" || uri.path().starts_with("/v1/text-to-speech/") {
        let (status, audio) = script.tts.clone();
        return (StatusCode::from_u16(status).unwrap(), audio).into_response();
    }
    if uri.path().ends_with("/audio/transcriptions") {
        let (status, text) = script.stt.clone();
        return (StatusCode::from_u16(status).unwrap(), text).into_response();
    }
    if uri.path().ends_with("/audio/speech") {
        if script.refuse_pcm && String::from_utf8_lossy(&body).contains("\"pcm\"") {
            return (StatusCode::BAD_REQUEST, r#"{"error":{"message":"unsupported response_format pcm"}}"#).into_response();
        }
        let (status, audio) = script.tts.clone();
        return (StatusCode::from_u16(status).unwrap(), audio).into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

/// PCM16 of `ms` milliseconds of a tone at `rate`, as bytes.
pub fn tone(ms: u32, rate: u32) -> Vec<u8> {
    (0..rate * ms / 1000).flat_map(|i| (((i as f32 * 0.05).sin() * 8000.0) as i16).to_le_bytes()).collect()
}

impl Fake {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake = Fake {
            base: format!("http://{}/v1", listener.local_addr().unwrap()),
            seen: Default::default(),
            script: Arc::new(Mutex::new(Script { stt: (200, r#"{"language":"english","duration":2.0,"text":"open the browser","segments":[{"avg_logprob":-0.2,"no_speech_prob":0.01}]}"#.into()), tts: (200, tone(300, 24_000)), refuse_pcm: false })),
        };
        let app = Router::new().fallback(answer).with_state(fake.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        fake
    }

    pub fn requests(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}
