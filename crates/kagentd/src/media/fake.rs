//! A fake OpenAI-compatible images server on loopback for the tests: it records each request and answers what the test scripted. No
//! network and no key of any provider is used. The shapes are from documentation, not recorded.

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use base64::Engine;

#[derive(Debug, Clone)]
pub struct Seen {
    pub path: String,
    pub authorization: Option<String>,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Seen {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// What the server answers.
pub struct Script {
    /// The status and body of `/images/generations` and `/images/edits`.
    pub images: (u16, String),
    pub stt: (u16, String),
    pub tts: (u16, Vec<u8>),
    /// A server with no MP3: a `mp3` speech request gets a 400, the others the audio.
    pub refuse_mp3: bool,
}

#[derive(Clone)]
pub struct Fake {
    pub base: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
    pub script: Arc<Mutex<Script>>,
}

/// A PNG of two colours, as bytes.
pub fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, _| if x % 6 < 3 { image::Rgb([200, 30, 30]) } else { image::Rgb([240, 240, 240]) });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

/// The answer of a generation with `n` pictures as base64.
pub fn b64_answer(n: usize, w: u32, h: u32) -> String {
    let one = base64::engine::general_purpose::STANDARD.encode(png(w, h));
    let data: Vec<String> = (0..n).map(|_| format!(r#"{{"b64_json":"{one}"}}"#)).collect();
    format!(r#"{{"created":1713833628,"data":[{}]}}"#, data.join(","))
}

async fn answer(State(f): State<Fake>, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let header = |n: &str| headers.get(n).and_then(|v| v.to_str().ok()).map(String::from);
    f.seen.lock().unwrap().push(Seen { path: uri.path().to_string(), authorization: header("authorization"), content_type: header("content-type").unwrap_or_default(), body: body.to_vec() });
    let script = f.script.lock().unwrap();
    let path = uri.path();
    if path.ends_with("/images/generations") || path.ends_with("/images/edits") {
        let (status, text) = script.images.clone();
        return (StatusCode::from_u16(status).unwrap(), [("content-type", "application/json")], text).into_response();
    }
    if path.ends_with("/audio/transcriptions") {
        let (status, text) = script.stt.clone();
        return (StatusCode::from_u16(status).unwrap(), text).into_response();
    }
    if path == "/v1/speak" || path.starts_with("/v1/text-to-speech/") {
        let (status, audio) = script.tts.clone();
        return (StatusCode::from_u16(status).unwrap(), audio).into_response();
    }
    if path.ends_with("/audio/speech") {
        if script.refuse_mp3 && String::from_utf8_lossy(&body).contains("\"mp3\"") {
            return (StatusCode::BAD_REQUEST, r#"{"error":{"message":"unsupported response_format mp3"}}"#).into_response();
        }
        let (status, audio) = script.tts.clone();
        return (StatusCode::from_u16(status).unwrap(), audio).into_response();
    }
    if path.starts_with("/files/") {
        return ([("content-type", "image/png")], png(48, 32)).into_response();
    }
    StatusCode::NOT_FOUND.into_response()
}

impl Fake {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let fake = Fake {
            base: format!("http://{addr}/v1"),
            seen: Default::default(),
            script: Arc::new(Mutex::new(Script {
                images: (200, b64_answer(1, 64, 48)),
                stt: (200, r#"{"language":"english","duration":2.0,"text":"open the browser","segments":[{"avg_logprob":-0.2,"no_speech_prob":0.01}]}"#.into()),
                tts: (200, b"ID3\x03\0\0\0\0\0\0fake mp3 bytes".to_vec()),
                refuse_mp3: false,
            })),
        };
        let app = Router::new().fallback(answer).with_state(fake.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        fake
    }

    pub fn requests(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    pub fn say(&self, status: u16, body: &str) {
        self.script.lock().unwrap().images = (status, body.to_string());
    }
}
