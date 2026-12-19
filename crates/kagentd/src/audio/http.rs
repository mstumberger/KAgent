//! `/api/voice/start|stop|mute|state|devices` (voice-audio.md section 6). The bearer layer of `/api` lets only the owner's token in: an
//! agent token gets 403 before it reaches these handlers. `start` is the owner's own request and makes the `OwnerStart`.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::session::{self, OwnerStart};
use crate::server::{error_body, ApiResult, HttpError};
use crate::AppState;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartBody {
    session: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MuteBody {
    on: bool,
}

/// `POST /api/voice/start {session?}`: the owner pressed Listen and the audio is the daemon's.
pub async fn start(State(st): State<Arc<AppState>>, body: Option<Json<StartBody>>) -> Response {
    let session = body.and_then(|b| b.0.session).filter(|s| !s.is_empty());
    match session::start(&st, OwnerStart::new(), session).await {
        Ok(s) => Json(json!({"session": s.session, "audio": "daemon", "echo": s.echo, "detail": s.echo_sentence})).into_response(),
        Err(e) => (StatusCode::CONFLICT, [(axum::http::header::CONTENT_TYPE, "application/json")], error_body(e.code(), e.sentence())).into_response(),
    }
}

/// `POST /api/voice/stop`: ends a daemon session; the microphone is closed before this answers.
pub async fn stop(State(st): State<Arc<AppState>>) -> StatusCode {
    st.voice_audio.stop_and_wait(std::time::Duration::from_secs(1)).await;
    StatusCode::NO_CONTENT
}

/// `POST /api/voice/mute {on}`.
pub async fn mute(State(st): State<Arc<AppState>>, Json(b): Json<MuteBody>) -> ApiResult<StatusCode> {
    if st.voice_audio.mute(b.on) {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(HttpError(StatusCode::CONFLICT, "not_running", "no voice session of the daemon runs".into()))
    }
}

/// `GET /api/voice/state`.
pub async fn state(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(st.voice_audio.state())
}

/// `GET /api/voice/devices`: the microphones and speakers `pactl` lists (node names), without monitors and KAgent's own nodes.
pub async fn devices() -> Json<Value> {
    let Ok(programs) = super::pw::locate() else { return Json(json!({"mics": [], "speakers": []})) };
    let Some(pactl) = programs.pactl else { return Json(json!({"mics": [], "speakers": []})) };
    let list = |what: &'static str| {
        let pactl = pactl.clone();
        async move {
            let out = kagent_core::footprint::tokio_command(&pactl).args(["list", "short", what]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true).output().await;
            out.map(|o| names(&String::from_utf8_lossy(&o.stdout))).unwrap_or_default()
        }
    };
    Json(json!({"mics": list("sources").await, "speakers": list("sinks").await}))
}

/// The node names of `pactl list short sources|sinks` that the owner may pick: no monitor, none of KAgent's, and only a valid name.
pub fn names(list: &str) -> Vec<Value> {
    list.lines()
        .filter_map(|l| l.split('\t').nth(1))
        .filter(|n| !n.ends_with(".monitor") && !n.starts_with("kagent_aec_") && kagent_core::platform::audio::check_device(n).is_ok())
        .map(|n| json!({"name": n}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_devices_are_the_nodes_without_monitors_and_without_kagents_own() {
        let list = "1\talsa_output.pci.analog-stereo\tPipeWire\ts16le 2ch\tRUNNING\n2\talsa_output.pci.analog-stereo.monitor\tPipeWire\ts16le\tIDLE\n3\tkagent_aec_sink\tPipeWire\ts16le\tIDLE\n4\tbluez_output.AA_BB.1\tPipeWire\ts16le\tIDLE\n5\tbad name\tx\n";
        let n: Vec<String> = names(list).iter().map(|v| v["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(n, ["alsa_output.pci.analog-stereo", "bluez_output.AA_BB.1"]);
    }
}
