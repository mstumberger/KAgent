//! The routes of the voice providers (voice-providers.md section 6, api.md): the catalog with what is set, the keys, and the two Test rows.

use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use base64::Engine;
use kagent_providers::voice::{catalog, wav, AudioFormat, Kind};
use serde::Deserialize;
use serde_json::{json, Value};

use super::keys;
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::AppState;

/// A test recording: at most this long (the page records 3 s).
const TEST_MAX_SECS: f64 = 15.0;
/// What the Test row of text to speech says.
pub const TEST_SENTENCE: &str = "This is KAgent. Can you hear me?";

fn failed(e: super::SpeechError) -> HttpError {
    let code = if matches!(e, super::SpeechError::NotSet(_)) { StatusCode::BAD_REQUEST } else { StatusCode::BAD_GATEWAY };
    HttpError(code, "speech_failed", e.plain())
}

/// The answer of `GET /api/voice/providers`: the catalog with whether each has a key (never the key), what is set, what is missing.
pub fn view(speech: &super::Speech, settings: &std::sync::RwLock<crate::settings::Settings>, usage: Value) -> Value {
    let providers: Vec<Value> = catalog::all()
        .into_iter()
        .map(|e| {
            let mut v = serde_json::to_value(&e).unwrap_or(Value::Null);
            v["hasKey"] = json!(speech.keys().has(&e.id));
            v
        })
        .collect();
    let v = settings.read().unwrap().voice_config();
    let section = |kind: Kind| match kind {
        Kind::Stt => json!({"provider": v.stt_provider, "model": v.stt_model, "url": v.stt_url, "missing": speech.missing(Kind::Stt)}),
        Kind::Tts => json!({"provider": v.tts_provider, "model": v.tts_model, "voice": v.tts_voice, "url": v.tts_url, "missing": speech.missing(Kind::Tts)}),
    };
    // The documented hosts of ElevenLabs, for its Region row (voice-providers.md section 10.3).
    let regions: Vec<Value> = kagent_providers::voice::elevenlabs::REGIONS.iter().map(|(id, host)| json!({"id": id, "host": host.trim_start_matches("https://")})).collect();
    let elevenlabs = json!({"region": v.elevenlabs_region, "regions": regions});
    json!({"providers": providers, "stt": section(Kind::Stt), "tts": section(Kind::Tts), "engine": v.engine, "usage": usage, "elevenlabs": elevenlabs})
}

/// `GET /api/voice/providers`.
pub async fn list(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(view(&st.speech, &st.settings, st.usage.speech_view()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeyBody {
    pub key: String,
}

/// `PUT /api/voice/providers/:id/key`: the answer says only that there is a key.
pub async fn put_key(State(st): State<Arc<AppState>>, Path(id): Path<String>, Json(body): Json<KeyBody>) -> ApiResult<Json<Value>> {
    if keys::slot(&id).is_none() {
        return Err(not_found(format!("no voice provider '{id}'")));
    }
    let key = keys::check(&body.key).map_err(bad_request)?;
    st.speech.keys().set(&id, key).await.map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the key could not be stored: {e:#}")))?;
    Ok(Json(json!({"id": id, "hasKey": true})))
}

/// `DELETE /api/voice/providers/:id/key`.
pub async fn delete_key(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if keys::slot(&id).is_none() {
        return Err(not_found(format!("no voice provider '{id}'")));
    }
    st.speech.keys().clear(&id).await.map_err(|e| HttpError(StatusCode::INTERNAL_SERVER_ERROR, "internal", format!("the key could not be removed: {e:#}")))?;
    Ok(Json(json!({"id": id, "hasKey": false})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SttTestBody {
    /// Base64 PCM16 little endian mono.
    pub audio: String,
    #[serde(default = "default_rate")]
    pub rate: u32,
}

fn default_rate() -> u32 {
    16_000
}

/// `POST /api/voice/test/stt`: one request, on the owner's click. The page's recording is transcribed and shown.
pub async fn test_stt(State(st): State<Arc<AppState>>, Json(body): Json<SttTestBody>) -> ApiResult<Json<Value>> {
    let pcm = base64::engine::general_purpose::STANDARD.decode(body.audio.trim()).map_err(|_| bad_request("the audio is not base64"))?;
    if !(8_000..=48_000).contains(&body.rate) {
        return Err(bad_request("the rate is between 8000 and 48000"));
    }
    let seconds = pcm.len() as f64 / 2.0 / f64::from(body.rate);
    if seconds > TEST_MAX_SECS {
        return Err(bad_request(format!("a test recording is at most {TEST_MAX_SECS} seconds")));
    }
    let picked = st.speech.pick(Kind::Stt).map_err(failed)?;
    let started = Instant::now();
    let language = None;
    let t = st.speech.transcribe(wav::from_pcm16(&pcm, body.rate), "audio/wav", language, Some(seconds)).await.map_err(failed)?;
    Ok(Json(json!({
        "text": t.text, "language": t.language, "seconds": t.seconds.unwrap_or(seconds), "lowConfidence": t.low_confidence,
        "tookMs": started.elapsed().as_millis() as u64, "provider": picked.entry.name, "model": picked.model,
    })))
}

/// `POST /api/voice/test/tts`: one request, on the owner's click. The audio is raw PCM16 for the page to play.
pub async fn test_tts(State(st): State<Arc<AppState>>) -> ApiResult<Json<Value>> {
    let picked = st.speech.pick(Kind::Tts).map_err(failed)?;
    let started = Instant::now();
    let audio = st.speech.speak(TEST_SENTENCE, AudioFormat::Pcm).await.map_err(failed)?;
    Ok(Json(json!({
        "audio": base64::engine::general_purpose::STANDARD.encode(&audio.bytes), "rate": audio.rate, "sentence": TEST_SENTENCE,
        "tookMs": started.elapsed().as_millis() as u64, "provider": picked.entry.name, "model": picked.model, "voice": picked.voice,
    })))
}
