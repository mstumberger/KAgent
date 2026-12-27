//! What a voice session hears from its other end (voice-audio.md section 5): one message type for both peers, a page on the `/live`
//! socket and the daemon's own audio. The engines (`mod.rs`, `pipeline/`) read a stream of `PeerMsg` and write JSON frames to a channel;
//! they do not know the socket.

use axum::extract::ws::{Message as WsMsg, WebSocket};
use futures::stream::{BoxStream, SplitStream};
use futures::StreamExt;
use serde_json::Value;

use super::protocol::decode_pcm16;

/// One thing the other end said.
#[derive(Debug, Clone, PartialEq)]
pub enum PeerMsg {
    /// `{"type": "start", "voice": "Kore"}`: the voice override, if any.
    Start { voice: Option<String> },
    /// 16 kHz mono PCM16 of the microphone.
    Audio(Vec<i16>),
    /// Typed words.
    Text(String),
    /// The playback began after silence (`started`) or ended; `chunk` is how many audio messages it had been given.
    Playback { started: bool, chunk: Option<u64> },
    Stop,
    /// The other end is gone.
    Closed,
}

/// Who holds the other end of a session: a page on the socket, or the daemon's own audio (`voice.audio = daemon`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Page,
    /// A Paired device through the Gateway: its own microphone and speaker.
    Phone,
    Daemon,
}

/// Whether a page holds one of the open sessions (`AppState::live_sessions`): a hidden window is closed unless one does
/// (`appwin::closing::page_needed`). A session of the daemon's audio or of a phone does not hold the window.
pub fn page_open(sessions: &std::collections::HashMap<String, Kind>) -> bool {
    sessions.values().any(|k| *k == Kind::Page)
}

/// What an engine reads.
pub type Peer = BoxStream<'static, PeerMsg>;

/// The message of one text frame of the page; `None` for a frame that says nothing (an unknown type, audio that is not base64 or is empty,
/// JSON that is not an object).
pub fn parse(text: &str) -> Option<PeerMsg> {
    let v: Value = serde_json::from_str(text).ok()?;
    match v.get("type").and_then(Value::as_str)? {
        "audio" => {
            let samples = decode_pcm16(v.get("data").and_then(Value::as_str).unwrap_or(""));
            (!samples.is_empty()).then_some(PeerMsg::Audio(samples))
        }
        "text" => Some(PeerMsg::Text(v.get("text").and_then(Value::as_str).unwrap_or("").to_string())),
        "playback" => Some(PeerMsg::Playback { started: v.get("state").and_then(Value::as_str) == Some("start"), chunk: v.get("chunk").and_then(Value::as_u64) }),
        "start" => Some(PeerMsg::Start { voice: v.get("voice").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from) }),
        "stop" => Some(PeerMsg::Stop),
        _ => None,
    }
}

/// The page's socket as a peer: text frames parsed, a close or an error is `Closed`, other frames are skipped.
pub fn socket_peer(rx: SplitStream<WebSocket>) -> Peer {
    rx.filter_map(|m| async move {
        match m {
            Ok(WsMsg::Text(t)) => parse(&t),
            Ok(WsMsg::Close(_)) | Err(_) => Some(PeerMsg::Closed),
            _ => None,
        }
    })
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    fn b64(samples: &[i16]) -> String {
        base64::engine::general_purpose::STANDARD.encode(samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>())
    }

    #[test]
    fn each_type_of_the_page_is_one_message() {
        let a = serde_json::json!({"type": "audio", "data": b64(&[1, -2, 300])}).to_string();
        assert_eq!(parse(&a), Some(PeerMsg::Audio(vec![1, -2, 300])));
        assert_eq!(parse(r#"{"type":"text","text":"hi"}"#), Some(PeerMsg::Text("hi".into())));
        assert_eq!(parse(r#"{"type":"text"}"#), Some(PeerMsg::Text(String::new())));
        assert_eq!(parse(r#"{"type":"start","voice":"Kore"}"#), Some(PeerMsg::Start { voice: Some("Kore".into()) }));
        assert_eq!(parse(r#"{"type":"start","voice":""}"#), Some(PeerMsg::Start { voice: None }));
        assert_eq!(parse(r#"{"type":"playback","state":"start","chunk":3}"#), Some(PeerMsg::Playback { started: true, chunk: Some(3) }));
        assert_eq!(parse(r#"{"type":"playback","state":"end","chunk":7}"#), Some(PeerMsg::Playback { started: false, chunk: Some(7) }));
        assert_eq!(parse(r#"{"type":"playback","state":"end"}"#), Some(PeerMsg::Playback { started: false, chunk: None }));
        assert_eq!(parse(r#"{"type":"stop"}"#), Some(PeerMsg::Stop));
    }

    #[test]
    fn only_a_page_session_holds_the_window() {
        let mut open = std::collections::HashMap::new();
        assert!(!page_open(&open));
        open.insert("a".to_string(), Kind::Daemon);
        assert!(!page_open(&open), "a daemon session does not keep a hidden window open (footprint.md section 8.1)");
        open.insert("c".to_string(), Kind::Phone);
        assert!(!page_open(&open), "nor does a phone's");
        open.insert("b".to_string(), Kind::Page);
        assert!(page_open(&open));
    }

    #[test]
    fn a_frame_that_says_nothing_is_dropped() {
        assert_eq!(parse(r#"{"type":"audio","data":"!!not base64!!"}"#), None, "bad base64");
        assert_eq!(parse(r#"{"type":"audio","data":""}"#), None, "empty audio");
        assert_eq!(parse(r#"{"type":"audio"}"#), None);
        assert_eq!(parse(r#"{"type":"wave"}"#), None, "an unknown type");
        assert_eq!(parse(r#"{"data":"x"}"#), None, "no type");
        assert_eq!(parse("not json"), None);
        assert_eq!(parse("[1,2]"), None);
    }
}
